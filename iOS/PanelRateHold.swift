import Foundation

/// The request that keeps the panel fast. It is made paused, asks only while
/// `isPaused` is false, and `invalidate()` withdraws it for good.
protocol PanelRateLink: AnyObject {
    var isPaused: Bool { get set }
    func invalidate()
}

/// A repeating main-thread timer; `cancel()` ends it.
protocol PanelRateTimer: AnyObject {
    func cancel()
}

/// Keeps a ProMotion panel at 120 Hz while a moving picture is on screen.
///
/// With nothing asking for more, iOS runs a ProMotion iPhone at 60 Hz under an
/// AVSampleBufferDisplayLayer. The stream's 60 fps and the panel's 60 Hz then
/// drift against each other: a frame waits up to 16.7 ms for its refresh, and
/// each time the two clocks cross, the layer shows only 45 to 55 of the 60
/// frames for several seconds. With the panel at 120 Hz every frame goes out
/// at the next 8.3 ms slot (iPhone 15 Pro, 60 fps stream: 59.9 shown instead
/// of 57.3, content to display 26.2 ms instead of 30.5).
///
/// The only way to ask for that is a display link, so the video view owns
/// one. Nothing is drawn in its callback. The link exists while all of this
/// holds, and is invalidated the moment any of it stops:
/// - the video view is in a window (it is built when a stream starts showing
///   and removed on disconnect),
/// - that window's screen refreshes faster than 60 Hz,
/// - the app is not in the background,
/// - Low Power Mode is off (iOS caps the link at 60 Hz there, so it would
///   tick for nothing).
///
/// While it exists the link is paused unless the picture moves. The sender
/// only sends frames that changed, so a still desktop sends none, and a
/// running link would pin the panel at 120 Hz where iOS otherwise lets it
/// idle. Frames that follow each other closely are motion: they unpause it,
/// and half a second without any pauses it again. Lone frames (a blinking
/// caret, the menu bar clock, a keystroke) neither unpause it nor keep it
/// running. Paused, the app asks for nothing, exactly as before this class
/// existed.
///
/// The background gate is app-level (`UIApplication` notifications): the app
/// has one scene. With several scenes each would need its own gate.
///
/// UIKit-free up to the `#if` below, so the lifecycle is unit tested with a
/// stand-in link, timer and clock. Main thread only, except `noteFrame()`.
final class PanelRateHold {
    /// Screens that report more than this are ProMotion (120 Hz). A 60 Hz
    /// screen gets no link: there is nothing faster to ask for.
    static let fastestOrdinaryPanelRate = 62

    static func wantsLink(panelRate: Int) -> Bool {
        panelRate > fastestOrdinaryPanelRate
    }

    /// Two frames no further apart than this are motion (7 fps and up).
    static let motionGap: TimeInterval = 0.15
    /// No motion for this long is a still picture.
    static let idleAfter: TimeInterval = 0.5
    /// How often a running link checks for that.
    static let idleCheckInterval: TimeInterval = 0.25

    /// What the hold listens to besides the screen and the frames.
    struct Signals {
        var center: NotificationCenter
        var background: Notification.Name
        var foreground: Notification.Name
        /// Posted on any thread.
        var powerStateChanged: Notification.Name
        var isForeground: () -> Bool
        var isLowPowerMode: () -> Bool
    }

    /// `UIScreen.maximumFramesPerSecond` of the screen the video is on, 0
    /// while it is on none. Cheap to set again with the same value.
    var panelRate = 0 {
        didSet { if panelRate != oldValue { reconcile() } }
    }

    private(set) var isForeground = true
    private(set) var isLowPowerMode = false

    /// A link exists (asking or paused).
    var isHolding: Bool { link != nil }
    /// The link exists and asks for the fast rate right now.
    var isAsking: Bool { link.map { !$0.isPaused } ?? false }

    private let makeLink: () -> PanelRateLink
    private let makeTimer: (TimeInterval, @escaping () -> Void) -> PanelRateTimer
    private let now: () -> TimeInterval
    private var link: PanelRateLink?
    private var idleTimer: PanelRateTimer?
    private var followed: (signals: Signals, tokens: [NSObjectProtocol])?

    /// Frames arrive on the receiver's queue.
    private let frameLock = NSLock()
    private var lastFrameAt = -TimeInterval.infinity
    private var lastMotionAt = -TimeInterval.infinity
    private var waitingForMotion = false

    init(makeLink: @escaping () -> PanelRateLink,
         makeTimer: @escaping (TimeInterval, @escaping () -> Void) -> PanelRateTimer
             = { MainQueueTimer(interval: $0, handler: $1) },
         now: @escaping () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }) {
        self.makeLink = makeLink
        self.makeTimer = makeTimer
        self.now = now
    }

    deinit {
        stopFollowing()
        idleTimer?.cancel()
        link?.invalidate()
    }

    /// Drops the link in the background and in Low Power Mode and brings it
    /// back afterwards. Calling it again replaces the earlier observers.
    func follow(_ signals: Signals) {
        stopFollowing()
        let center = signals.center
        let tokens = [
            center.addObserver(forName: signals.background, object: nil, queue: nil) { [weak self] _ in
                self?.isForeground = false
                self?.reconcile()
            },
            center.addObserver(forName: signals.foreground, object: nil, queue: nil) { [weak self] _ in
                self?.isForeground = true
                self?.reconcile()
            },
            center.addObserver(forName: signals.powerStateChanged, object: nil, queue: .main) { [weak self] _ in
                self?.isLowPowerMode = signals.isLowPowerMode()
                self?.reconcile()
            },
        ]
        followed = (signals, tokens)
        isForeground = signals.isForeground()
        isLowPowerMode = signals.isLowPowerMode()
        reconcile()
    }

    /// A frame was handed to the video layer. Any thread.
    func noteFrame() {
        let time = now()
        frameLock.lock()
        let isMotion = time - lastFrameAt <= Self.motionGap
        lastFrameAt = time
        if isMotion { lastMotionAt = time }
        let wake = waitingForMotion && isMotion
        if wake { waitingForMotion = false }
        frameLock.unlock()
        guard wake else { return }
        if Thread.isMainThread {
            resume()
        } else {
            DispatchQueue.main.async { [weak self] in self?.resume() }
        }
    }

    private func stopFollowing() {
        guard let followed else { return }
        followed.tokens.forEach(followed.signals.center.removeObserver)
        self.followed = nil
    }

    /// One link at most: every input change lands here, and a link is only
    /// made when there is none and only dropped by invalidating it.
    private func reconcile() {
        let wanted = isForeground && !isLowPowerMode && Self.wantsLink(panelRate: panelRate)
        if wanted, link == nil {
            link = makeLink()
            setWaitingForMotion(true)
        } else if !wanted, let running = link {
            link = nil
            stopIdleTimer()
            setWaitingForMotion(false)
            running.invalidate()
        }
    }

    /// The picture moves: ask, and watch for it to stop.
    private func resume() {
        guard let link else { return }
        link.isPaused = false
        stopIdleTimer()
        idleTimer = makeTimer(Self.idleCheckInterval) { [weak self] in self?.pauseIfStill() }
    }

    private func pauseIfStill() {
        guard let link else { return }
        frameLock.lock()
        // Motion, not any frame: a caret that blinks every half second must
        // not hold a running link awake.
        let still = now() - lastMotionAt >= Self.idleAfter
        if still { waitingForMotion = true }
        frameLock.unlock()
        guard still else { return }
        link.isPaused = true
        stopIdleTimer()
    }

    private func stopIdleTimer() {
        idleTimer?.cancel()
        idleTimer = nil
    }

    private func setWaitingForMotion(_ waiting: Bool) {
        frameLock.lock()
        waitingForMotion = waiting
        frameLock.unlock()
    }
}

/// The idle check of a running link, on the main queue.
private final class MainQueueTimer: PanelRateTimer {
    private let source = DispatchSource.makeTimerSource(queue: .main)

    init(interval: TimeInterval, handler: @escaping () -> Void) {
        source.schedule(deadline: .now() + interval, repeating: interval, leeway: .milliseconds(50))
        source.setEventHandler(handler: handler)
        source.resume()
    }

    deinit { source.cancel() }

    func cancel() { source.cancel() }
}

#if canImport(UIKit)
import UIKit

extension PanelRateHold {
    /// The hold the video view owns: a real display link, dropped in the
    /// background and in Low Power Mode.
    static func forVideoView() -> PanelRateHold {
        let hold = PanelRateHold { DisplayLinkRequest() }
        hold.follow(Signals(
            center: .default,
            background: UIApplication.didEnterBackgroundNotification,
            foreground: UIApplication.willEnterForegroundNotification,
            powerStateChanged: .NSProcessInfoPowerStateDidChange,
            isForeground: { UIApplication.shared.applicationState != .background },
            isLowPowerMode: { ProcessInfo.processInfo.isLowPowerModeEnabled }))
        return hold
    }
}

/// A display link asking for 80 to 120 Hz, 120 preferred. The range is fixed
/// whatever the stream's rate: a link that follows a 60 fps stream is granted
/// 16.7 ms and the panel behaves as if there were no link.
///
/// On an iPhone the request is capped at 60 Hz unless the Info.plist carries
/// `CADisableMinimumFrameDurationOnPhone` (see project.yml).
private final class DisplayLinkRequest: PanelRateLink {
    /// The link retains its target, so the target is an object of its own
    /// that knows nothing: no cycle, whoever forgets to invalidate.
    private final class Target: NSObject {
        // Probe for the 120 Hz fork: what iOS actually grants the request,
        // logged every 5 s while the link runs. Ticks are refreshes of the
        // panel, so this is the panel's rate, not the stream's.
        private var lastTick: CFTimeInterval = 0
        private var running: CFTimeInterval = 0   // time spent ticking, pauses left out
        private var ticks = 0
        private var grantedSum: CFTimeInterval = 0

        @objc func tick(_ link: CADisplayLink) {
            let gap = link.timestamp - lastTick
            lastTick = link.timestamp
            guard gap > 0, gap < 0.1 else { return }   // first tick after a pause
            ticks += 1
            running += gap
            grantedSum += link.targetTimestamp - link.timestamp
            guard running >= 5 else { return }
            Log.info(String(format: "panel rate: %.1f Hz over %.1f s of motion, granted %.2f ms",
                            Double(ticks) / running, running, grantedSum / Double(ticks) * 1000))
            running = 0; ticks = 0; grantedSum = 0
        }
    }

    private let link: CADisplayLink

    init() {
        link = CADisplayLink(target: Target(), selector: #selector(Target.tick(_:)))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 80, maximum: 120, preferred: 120)
        link.isPaused = true
        link.add(to: .main, forMode: .common)
        Log.info("panel rate: ready to ask for 120 Hz while the picture moves")
    }

    var isPaused: Bool {
        get { link.isPaused }
        set { link.isPaused = newValue }
    }

    func invalidate() {
        link.invalidate()
        Log.info("panel rate: request withdrawn")
    }
}
#endif
