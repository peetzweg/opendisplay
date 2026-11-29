import Foundation

/// The request that keeps the panel fast; `invalidate()` withdraws it.
protocol PanelRateLink: AnyObject {
    func invalidate()
}

/// Keeps a ProMotion panel at 120 Hz while the video is on screen.
///
/// With nothing asking for more, iOS runs a ProMotion iPhone at 60 Hz under an
/// AVSampleBufferDisplayLayer. The stream's 60 fps and the panel's 60 Hz then
/// drift against each other: a frame waits up to 16.7 ms for its refresh, and
/// each time the two clocks cross, the layer shows only 45 to 55 of the 60
/// frames for 15 to 20 s. With the panel at 120 Hz every frame goes out at the
/// next 8.3 ms slot (iPhone 15 Pro, 60 fps stream: 59.9 shown instead of 56.6,
/// content to display 25.0 ms instead of 29.8).
///
/// The only way to ask for that is a display link, so one runs while the video
/// is shown. Nothing is drawn in its callback. It exists exactly while all of
/// this holds, and is invalidated the moment any of it stops:
/// - the video view is in a window (it is built when a stream starts showing
///   and removed on disconnect),
/// - that window's screen refreshes faster than 60 Hz,
/// - the app is not in the background.
///
/// UIKit-free up to the `#if` below, so the lifecycle is unit tested with a
/// stand-in link. Main thread only.
final class PanelRateHold {
    /// Screens that report more than this are ProMotion (120 Hz). A 60 Hz
    /// screen gets no link: there is nothing faster to ask for.
    static let fastestOrdinaryPanelRate = 62

    static func wantsLink(panelRate: Int) -> Bool {
        panelRate > fastestOrdinaryPanelRate
    }

    /// `UIScreen.maximumFramesPerSecond` of the screen the video is on, 0
    /// while it is on none.
    var panelRate = 0 {
        didSet { reconcile() }
    }

    private(set) var isForeground = true {
        didSet { reconcile() }
    }

    var isHolding: Bool { link != nil }

    private let makeLink: () -> PanelRateLink
    private var link: PanelRateLink?
    private var observed: (center: NotificationCenter, tokens: [NSObjectProtocol])?

    init(makeLink: @escaping () -> PanelRateLink) {
        self.makeLink = makeLink
    }

    deinit {
        stopFollowing()
        link?.invalidate()
    }

    /// Drops the link while the app is in the background and brings it back on
    /// return. Calling it again replaces the earlier observers.
    func follow(_ center: NotificationCenter, background: Notification.Name,
                foreground: Notification.Name, isForegroundNow: Bool) {
        stopFollowing()
        let tokens = [
            center.addObserver(forName: background, object: nil, queue: nil) { [weak self] _ in
                self?.isForeground = false
            },
            center.addObserver(forName: foreground, object: nil, queue: nil) { [weak self] _ in
                self?.isForeground = true
            },
        ]
        observed = (center, tokens)
        isForeground = isForegroundNow
    }

    private func stopFollowing() {
        guard let observed else { return }
        observed.tokens.forEach(observed.center.removeObserver)
        self.observed = nil
    }

    /// One link at most: every input change lands here, and a link is only
    /// made when there is none and only dropped by invalidating it.
    private func reconcile() {
        let wanted = isForeground && Self.wantsLink(panelRate: panelRate)
        if wanted, link == nil {
            link = makeLink()
        } else if !wanted, let running = link {
            link = nil
            running.invalidate()
        }
    }
}

#if canImport(UIKit)
import UIKit

extension PanelRateHold {
    /// The hold the video view owns: a real display link, dropped in the
    /// background.
    static func forVideoView() -> PanelRateHold {
        let hold = PanelRateHold { DisplayLinkRequest() }
        hold.follow(.default,
                    background: UIApplication.didEnterBackgroundNotification,
                    foreground: UIApplication.willEnterForegroundNotification,
                    isForegroundNow: UIApplication.shared.applicationState != .background)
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
        @objc func tick(_ link: CADisplayLink) {}
    }

    private let link: CADisplayLink

    init() {
        link = CADisplayLink(target: Target(), selector: #selector(Target.tick(_:)))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 80, maximum: 120, preferred: 120)
        link.add(to: .main, forMode: .common)
        Log.info("panel rate: asking for 120 Hz while the video is shown")
    }

    func invalidate() {
        link.invalidate()
        Log.info("panel rate: request withdrawn")
    }
}
#endif
