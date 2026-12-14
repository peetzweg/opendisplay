// The look of a push through the input portal (PROTOCOL.md 6.8). As the
// pointer nears an open edge of the virtual display, a lip emerges from that
// edge beside it and grows the closer it gets: there is something beyond.
// Pushing against the edge grows it the rest of the way; it springs back
// when the hand lets go and pops when the pointer goes through. Coming back
// plays the pop the other way round where the pointer lands.
//
// It is drawn on the virtual display itself, so the stream carries it to
// the receiver like everything else there: nothing to add to the protocol,
// and it works with every receiver that offers the portal. The pointer is
// held at the edge while it pushes, so the stream's delay is not visible.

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
}

final class PortalPushLip {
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

    // The tap thread posts here; the main thread draws.
    private let lock = NSLock()
    private var latest: (state: PortalEdgeDetector.PushState, display: CGDirectDisplayID)?
    private var posts = 0
    private var running = false

    // Main thread only.
    private var panel: NSPanel?
    private let shape = CAShapeLayer()
    private var timer: Timer?
    private var lastStep: TimeInterval = 0
    // Quick enough to keep up with a push that takes 0.1 s.
    private var amount = LipSpring(response: 0.1, damping: 0.8)
    private var along = LipSpring(response: 0.08, damping: 1)
    private var placed: (edge: PortalWire.Edge, display: CGDirectDisplayID)?
    private var pop: (start: TimeInterval, amount: Double, along: Double)?
    private var arrival: TimeInterval?

    /// How much of the lip to show: nearness first, then the push.
    static func target(for state: PortalEdgeDetector.PushState, at now: TimeInterval) -> Double {
        let push = state.progress(at: now)
        return push > 0 ? nearShare + (1 - nearShare) * push
                        : nearShare * state.nearness * state.nearness
    }

    /// The pointer near an open edge after a move, or nil once it is not.
    /// Called on the tap thread; returns at once.
    func post(_ state: PortalEdgeDetector.PushState?, display: CGDirectDisplayID) {
        lock.lock()
        latest = state.map { ($0, display) }
        posts += 1
        // Also for a nil: a lip that has come to rest is still on screen.
        let start = !running
        running = true
        lock.unlock()
        if start { DispatchQueue.main.async { self.start() } }
    }

    /// The pointer went through. Called on the tap thread.
    func wentThrough() {
        lock.lock()
        latest = nil
        posts += 1
        let start = !running
        running = true
        lock.unlock()
        DispatchQueue.main.async {
            if start { self.start() }
            self.arrival = nil
            if self.placed != nil {
                self.pop = (ProcessInfo.processInfo.systemUptime,
                            max(self.amount.value, Self.popShare), self.along.value)
            }
        }
    }

    /// The pointer came back through the edge it is now near (posted just
    /// before). Called on the tap thread.
    func cameBack() {
        lock.lock()
        posts += 1
        let start = !running
        running = true
        lock.unlock()
        DispatchQueue.main.async {
            if start { self.start() }
            self.pop = nil
            self.arrival = ProcessInfo.processInfo.systemUptime
        }
    }

    // MARK: - Drawing

    private func start() {
        guard timer == nil else { return }
        lastStep = ProcessInfo.processInfo.systemUptime
        // A timer rather than a display link: it runs the same on a
        // virtual display, and only while there is something to show.
        let timer = Timer(timeInterval: 1.0 / 120, repeats: true) { [weak self] _ in self?.step() }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    private func step() {
        let now = ProcessInfo.processInfo.systemUptime
        let dt = min(now - lastStep, 1.0 / 30)
        lastStep = now
        lock.lock()
        let current = latest, seen = posts
        lock.unlock()

        let reduceMotion = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        amount.damping = reduceMotion ? 1 : 0.8

        if let pop {
            let t = min((now - pop.start) / Self.popDuration, 1)
            let eased = 1 - pow(1 - t, 3)
            let grow = reduceMotion ? 0 : eased
            draw(amount: pop.amount * (1 + 0.6 * grow), widthScale: 1 + 0.5 * grow,
                 along: pop.along, opacity: 1 - eased)
            guard t >= 1 else { return }
            self.pop = nil
            amount = LipSpring(response: amount.response, damping: amount.damping)
        }

        if let current, placed?.edge != current.state.edge || placed?.display != current.display {
            place(on: current.state.edge, display: current.display)
            along = LipSpring(value: current.state.along, response: along.response,
                              damping: along.damping)
        }

        if let arrival {
            // The pop in reverse: wide and faint, drawing in to the lip,
            // which the spring then takes to how near the pointer is.
            let t = min((now - arrival) / Self.popDuration, 1)
            let eased = 1 - pow(1 - t, 3)
            let grow = reduceMotion ? 0 : 1 - eased
            draw(amount: Self.popShare * (1 + 0.6 * grow), widthScale: 1 + 0.5 * grow,
                 along: along.value, opacity: eased)
            guard t >= 1 else { return }
            self.arrival = nil
            amount = LipSpring(value: Self.popShare, response: amount.response, damping: amount.damping)
        }

        var target = 0.0, alongTarget = along.value, pushing = false
        if let current {
            target = Self.target(for: current.state, at: now)
            alongTarget = current.state.along
            // Until the hand has let go, its progress can still drop
            // without a new event.
            pushing = current.state.pushing
                && now - current.state.last <= PortalEdgeDetector.letGo
        }
        amount.step(to: target, dt: dt)
        along.step(to: alongTarget, dt: dt)
        let still = !pushing && amount.settled(at: target)
            && abs(along.value - alongTarget) < 0.0005 && abs(along.velocity) < 0.01
        if still {
            amount = LipSpring(value: target, response: amount.response, damping: amount.damping)
            along = LipSpring(value: alongTarget, response: along.response, damping: along.damping)
        }
        draw(amount: max(amount.value, 0), widthScale: 0.55 + 0.45 * min(max(amount.value, 0), 1.2),
             along: along.value, opacity: 1)
        if still { pause(hide: current == nil, seen: seen) }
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
            panel?.orderOut(nil)
            placed = nil
        }
    }

    /// A strip along the edge, on the virtual display, above everything
    /// there (menus and full-screen apps included) and never in the way of
    /// the pointer.
    private func place(on edge: PortalWire.Edge, display: CGDirectDisplayID) {
        guard let screen = NSScreen.screens.first(where: {
            ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID) == display
        }) else { return }
        let panel = self.panel ?? makePanel()
        let f = screen.frame, strip = Self.depth * 4
        let frame: NSRect
        switch edge {
        case .top: frame = NSRect(x: f.minX, y: f.maxY - strip, width: f.width, height: strip)
        case .bottom: frame = NSRect(x: f.minX, y: f.minY, width: f.width, height: strip)
        case .left: frame = NSRect(x: f.minX, y: f.minY, width: strip, height: f.height)
        case .right: frame = NSRect(x: f.maxX - strip, y: f.minY, width: strip, height: f.height)
        }
        panel.setFrame(frame, display: false)
        shape.frame = CGRect(origin: .zero, size: frame.size)
        // The shadow falls into the display, away from the edge.
        switch edge {
        case .top: shape.shadowOffset = CGSize(width: 0, height: -1)
        case .bottom: shape.shadowOffset = CGSize(width: 0, height: 1)
        case .left: shape.shadowOffset = CGSize(width: 1, height: 0)
        case .right: shape.shadowOffset = CGSize(width: -1, height: 0)
        }
        panel.orderFrontRegardless()
        placed = (edge, display)
    }

    private func makePanel() -> NSPanel {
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
        let view = NSView()
        view.wantsLayer = true
        panel.contentView = view
        // White with a hairline and a soft shadow: it reads on a dark
        // wallpaper and on a white window alike.
        shape.fillColor = NSColor(white: 1, alpha: 0.94).cgColor
        shape.strokeColor = NSColor(white: 0, alpha: 0.2).cgColor
        shape.lineWidth = 0.5
        shape.shadowColor = NSColor.black.cgColor
        shape.shadowRadius = 3
        shape.actions = ["path": NSNull(), "opacity": NSNull(), "shadowOpacity": NSNull()]
        view.layer?.addSublayer(shape)
        self.panel = panel
        return panel
    }

    /// The lip as a bell along the edge: `amount` of a full push deep,
    /// centered `along` the edge (0...1).
    private func draw(amount: Double, widthScale: Double, along: Double, opacity: Double) {
        guard let placed, let size = panel?.frame.size else { return }
        let horizontal = placed.edge == .top || placed.edge == .bottom
        let length = horizontal ? size.width : size.height
        let depth = Self.depth * CGFloat(amount)
        let half = Self.width * CGFloat(widthScale) / 2
        let center = CGFloat(along) * length
        // Edge space: u along the edge (from its left or top end), v into
        // the display. Mapped onto the strip's own coordinates (y up).
        func point(_ u: CGFloat, _ v: CGFloat) -> CGPoint {
            switch placed.edge {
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
