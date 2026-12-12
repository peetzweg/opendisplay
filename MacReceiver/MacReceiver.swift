// The receiver (issues #82/#17): this Mac listens exactly like the iPhone
// does — Bonjour-advertised TCP listener, hello with its own panel size — and
// renders the incoming stream, so a spare Mac becomes a display for another
// Mac. The pipeline is the shared StreamReceiver core; this file is only the
// AppKit shell around it: lifecycle, the video window, cursor drawing, and
// keeping the machine awake while it serves as a screen. It ships as its own
// app (OpenSidecarMacReceiver target, macOS 12+) so old Macs can be displays.
//
// This Mac's own mouse over the video drives the sender's pointer there
// (#147, PROTOCOL.md 6.9); its keyboard is not forwarded yet.

import AppKit
import AVFoundation
import VideoToolbox
import Combine
import IOKit.pwr_mgt
import SwiftUI

@MainActor
final class ReceiverController: ObservableObject {
    static let shared = ReceiverController()

    // A fresh StreamReceiver per activation: stop() tears the old one down
    // and drops it, so listener/decoder state can't leak across mode flips.
    // Nil whenever receiver mode is off.
    @Published private(set) var receiver: StreamReceiver?
    // Summaries for views that don't observe the receiver itself (menu bar
    // icon, status bar): a sender is connected / frames are on screen.
    @Published private(set) var connected = false
    @Published private(set) var streaming = false
    /// "Shared mouse and keyboard" is on but this app lacks Accessibility.
    @Published private(set) var sharedInputNeedsPermission = false

    var active: Bool { receiver != nil }

    private var window: NSWindow?
    private var cancellables = Set<AnyCancellable>()
    private var sleepActivity: NSObjectProtocol?
    private var screenObserver: NSObjectProtocol?
    private var screenSleepObservers: [NSObjectProtocol] = []
    private let fullscreenPreference = FullscreenPreference()
    private var windowObservers: [NSObjectProtocol] = []
    private var windowCloseTimer: DispatchWorkItem?
    private var portal: PortalInjector?
    private var videoView: ReceiverVideoView? { window?.contentView as? ReceiverVideoView }

    private var fallbackName: String { Host.current().localizedName ?? "Mac" }

    func start() {
        guard receiver == nil else { return }
        // Legacy senders understand only this rectangle; new senders also
        // receive it as an H.264 capability and intersect it with their own
        // codec constraints. 4096x2304 is the practical H.264 hardware-decode
        // ceiling measured across Intel and Apple-silicon Macs, rather than an
        // iMac-model exception.
        //
        // With a hardware HEVC decoder we also offer HEVC up to 5120x2880, so
        // 4K and 5K panels can be sent 1:1 (the sender prefers HEVC). 5K is the
        // largest raster measured live, on the oldest such Mac tested (a 2017
        // Intel iMac); larger panels get a 5K stream scaled to fit.
        //
        // Both are landscape limits; `announcePanel` swaps them for a portrait
        // panel (PROTOCOL.md 6.5), so a rotated 5K is not shrunk (#324).
        let receiver = StreamReceiver(displayLayer: AVSampleBufferDisplayLayer(),
                                      deviceKind: "Mac",
                                      fallbackServiceName: fallbackName,
                                      maxEncodeWide: Self.h264Limit.width,
                                      maxEncodeHigh: Self.h264Limit.height,
                                      hevcCapability: Self.hevcLimit.map {
                                          VideoCapability(codec: "hevc", maxWidth: $0.width,
                                                          maxHeight: $0.height, maxFrameRate: 60)
                                      })
        let saved = UserDefaults.standard.string(forKey: "receiverName")
        receiver.serviceName = (saved?.isEmpty == false) ? saved! : fallbackName
        announcePanel(to: receiver)
        receiver.powerActions = PowerControl.supported
        receiver.onPowerAction = { [weak self] action in self?.perform(action) }
        self.receiver = receiver
        portal = PortalInjector(
            receiver: receiver,
            geometry: { [weak self] in self?.videoView?.portalGeometry() },
            windowNumber: { [weak self] in self?.window?.windowNumber },
            onAway: { [weak self] away in self?.videoView?.setPointerAway(away) },
            onNeedsPermission: { [weak self] missing in
                if self?.sharedInputNeedsPermission != missing {
                    self?.sharedInputNeedsPermission = missing
                }
            })
        receiver.start(port: 9000)

        receiver.$connected
            .removeDuplicates()
            .receive(on: DispatchQueue.main)
            .sink { [weak self] connected in
                self?.connected = connected
            }
            .store(in: &cancellables)
        // Streaming = connected and the video format is known — that's when
        // the window has something to show (and when to take it down again).
        receiver.$connected.combineLatest(receiver.$videoSize)
            .map { $0 && $1 != .zero }
            .removeDuplicates()
            .receive(on: DispatchQueue.main)
            .sink { [weak self] streaming in
                self?.streaming = streaming
                self?.updateSleepAssertion(streaming)
                if streaming { self?.showWindow() } else { self?.scheduleCloseWindow() }
            }
            .store(in: &cancellables)

        // The receiving Mac's own panel went dark (idle sleep, lid) — nobody
        // can see the stream, so tell the sender exactly like a locked
        // iPhone does; it drops its display and arms a reconnect. On wake
        // the listener comes back and the sender redials.
        let workspace = NSWorkspace.shared.notificationCenter
        screenSleepObservers = [
            workspace.addObserver(forName: NSWorkspace.screensDidSleepNotification,
                                  object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in
                    Log.info("screens slept — announcing sleeping to the sender")
                    self?.receiver?.enterSleep()
                }
            },
            workspace.addObserver(forName: NSWorkspace.screensDidWakeNotification,
                                  object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in self?.receiver?.ensureListening() }
            },
        ]

        // Display-mode changes move the goalposts mid-session (the announced
        // panel is the sender's virtual-display size) — re-announce, the
        // sender rebuilds. The Mac analogue of iPhone rotation.
        screenObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification,
            object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                guard let self, let receiver = self.receiver else { return }
                self.announcePanel(to: receiver)
            }
        }
        Log.info("receiver mode started (advertising \"\(receiver.serviceName)\")")
    }

    /// Leave receiver mode. `completion` fires once "closing" has gone out
    /// to a live sender (or a second has passed) — the quit path waits on it
    /// so the sender ends its session instead of retrying a dead peer.
    func stop(completion: (() -> Void)? = nil) {
        guard let receiver else { completion?(); return }
        cancellables.removeAll()
        windowCloseTimer?.cancel()
        windowCloseTimer = nil
        if let screenObserver { NotificationCenter.default.removeObserver(screenObserver) }
        screenObserver = nil
        let workspace = NSWorkspace.shared.notificationCenter
        screenSleepObservers.forEach { workspace.removeObserver($0) }
        screenSleepObservers = []
        portal?.stop()
        portal = nil
        receiver.stop(completion: completion)
        self.receiver = nil
        connected = false
        streaming = false
        closeWindow()
        updateSleepAssertion(false)
        Log.info("receiver mode stopped")
    }

    /// The sender asked this Mac to power off (PROTOCOL.md 6.6). Say
    /// "closing" first, so the sender ends the session instead of redialing
    /// a Mac that is going away.
    private func perform(_ action: PowerAction) {
        guard let receiver else { return }
        Log.info("power \(action.rawValue): saying goodbye to the sender")
        switch action {
        case .shutdown:
            receiver.shutDown {
                DispatchQueue.main.async {
                    PowerControl.perform(.shutdown)
                    // An app with unsaved changes can cancel the shutdown:
                    // take the listener back so this Mac is a display again.
                    DispatchQueue.main.asyncAfter(deadline: .now() + 60) { [weak self] in
                        self?.receiver?.ensureListening()
                    }
                }
            }
        }
    }

    /// The panel's "Shared mouse and keyboard" switch changed (PROTOCOL.md
    /// 6.8). Turning it on is the moment to ask for Accessibility.
    func sharedInputChanged(_ on: Bool) {
        if on { portal?.requestPermission() }
        portal?.applySetting()
    }

    func requestSharedInputPermission() {
        portal?.requestPermission()
    }

    /// The switch is being turned off with the very pointer it would send
    /// home. A Mac used as a display often has no mouse of its own, so
    /// nobody could turn it on again: the panel asks first. Only what is
    /// plainly a hand on this Mac's own mouse or keyboard is not asked.
    var sharedInputOffNeedsConfirmation: Bool {
        guard portal?.visiting == true else { return false }
        guard let event = NSApp.currentEvent else { return true }
        let ownHardware: Set<NSEvent.EventType> = [.leftMouseDown, .leftMouseUp, .keyDown, .keyUp]
        return !(ownHardware.contains(event.type) && event.cgEvent != nil && !PortalInjector.posted(event))
    }

    /// Re-published name from the panel's text field. Empty falls back to the
    /// computer name (mirrors the iOS Settings behavior).
    func setAdvertisedName(_ name: String) {
        UserDefaults.standard.set(name, forKey: "receiverName")
        receiver?.setServiceName(name)
    }

    /// The panel this Mac offers as a display: the primary screen's current
    /// framebuffer. A Retina panel announces its @2x pixels, which maps 1:1
    /// onto the sender's @2x HiDPI virtual display.
    ///
    /// Minus the menu-bar/notch strip: native full screen never covers it on
    /// notched panels (the fullscreen window is the screen shrunk by
    /// safeAreaInsets.top — zero on notch-less displays). Announcing the
    /// full panel would letterbox full screen on every side AND render the
    /// remote menu bar physically behind the notch; announcing the safe
    /// rect makes full screen exactly 1:1.
    ///
    /// Legacy fields (deprecated, read by older senders): the panel's
    /// *point* size at 2x, so a non-Retina panel still gets its point
    /// geometry from a sender that only builds 2x displays.
    ///
    /// `hello.panel` (PROTOCOL.md 6.7) carries the facts instead: physical
    /// pixels of the native mode (minus the notch strip), the real backing
    /// scale, and the current "looks like" size, from which the sender
    /// decides the desktop (1x for a non-Retina panel, #344).
    private func announcePanel(to receiver: StreamReceiver) {
        guard let screen = NSScreen.screens.first else { return }
        let legacyScale = max(screen.backingScaleFactor, 2)
        let inset = screen.safeAreaInsets.top
        let height = screen.frame.height - inset
        let displayID = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")]
            as? CGDirectDisplayID
        if let displayID, let mode = CGDisplayCopyDisplayMode(displayID), mode.refreshRate > 0 {
            receiver.setDisplayMaxFrameRate(Int(mode.refreshRate.rounded()))
        } else {
            receiver.setDisplayMaxFrameRate(60)
        }

        let portrait = screen.frame.height > screen.frame.width
        let native = displayID.flatMap(Self.nativePixels(of:))
            ?? PanelSize(width: Int(screen.frame.width * screen.backingScaleFactor),
                         height: Int(screen.frame.height * screen.backingScaleFactor))
        // A rotated display reports a rotated frame; orient the native mode
        // like it.
        let long = max(native.width, native.height), short = min(native.width, native.height)
        let nativeWide = portrait ? short : long
        let nativeHigh = portrait ? long : short
        let strip = screen.frame.height > 0
            ? Int((inset * CGFloat(nativeHigh) / screen.frame.height).rounded()) : 0
        let panel = PanelAnnouncement(pixelsWide: nativeWide, pixelsHigh: nativeHigh - strip,
                                      scale: Double(screen.backingScaleFactor),
                                      pointsWide: Int(screen.frame.width),
                                      pointsHigh: Int(height))

        func oriented(_ size: PanelSize) -> PanelSize {
            portrait ? PanelSize(width: size.height, height: size.width) : size
        }
        let h264 = oriented(Self.h264Limit)
        let limitsChanged = receiver.setDecodeLimits(
            maxEncodeWide: h264.width, maxEncodeHigh: h264.height,
            hevc: Self.hevcLimit.map(oriented).map {
                VideoCapability(codec: "hevc", maxWidth: $0.width, maxHeight: $0.height,
                                maxFrameRate: 60)
            })
        receiver.setPanel(pixelsWide: Int(screen.frame.width * legacyScale),
                          pixelsHigh: Int(height * legacyScale),
                          scale: Double(legacyScale),
                          panel: panel, limitsChanged: limitsChanged)
    }

    /// Landscape decode limits; see `start`.
    private static let h264Limit = PanelSize(width: 4096, height: 2304)
    private static let hevcLimit: PanelSize? = VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC)
        ? PanelSize(width: 5120, height: 2880) : nil

    /// The panel's physical pixels: its native mode, not the current mode,
    /// whose pixel size is the backing store (6400x3600 at a scaled 5K mode).
    private static func nativePixels(of display: CGDirectDisplayID) -> PanelSize? {
        let opts = [kCGDisplayShowDuplicateLowResolutionModes: kCFBooleanTrue] as CFDictionary
        guard let modes = CGDisplayCopyAllDisplayModes(display, opts) as? [CGDisplayMode],
              !modes.isEmpty else { return nil }
        // IOGraphicsTypes.h. Not every Mac sets the native flag (a 2017 iMac
        // on macOS 13 does not), but the default mode always runs at the
        // panel's pixels; failing both, the largest 1x mode is the panel.
        let nativeFlag: UInt32 = 0x0200_0000   // kDisplayModeNativeFlag
        let defaultFlag: UInt32 = 0x0000_0004  // kDisplayModeDefaultFlag
        let byArea: (CGDisplayMode, CGDisplayMode) -> Bool = {
            $0.pixelWidth * $0.pixelHeight < $1.pixelWidth * $1.pixelHeight
        }
        let mode = modes.first(where: { $0.ioFlags & nativeFlag != 0 })
            ?? modes.first(where: { $0.ioFlags & defaultFlag != 0 })
            ?? modes.filter({ $0.pixelWidth == $0.width }).max(by: byArea)
            ?? modes.max(by: byArea)!
        return PanelSize(width: mode.pixelWidth, height: mode.pixelHeight)
    }

    // MARK: - Video window

    /// Bring the video window (back) up — also bound to the panel button for
    /// when the user closed the window while the stream keeps running.
    func showWindow() {
        guard let receiver, streaming || window != nil else { return }
        windowCloseTimer?.cancel()
        windowCloseTimer = nil
        var created = false
        if window == nil {
            let w = NSWindow(contentRect: initialContentRect(video: receiver.videoSize),
                             styleMask: [.titled, .closable, .miniaturizable, .resizable],
                             backing: .buffered, defer: false)
            w.title = "OpenDisplay"
            let view = ReceiverVideoView(receiver: receiver)
            // While the sender's pointer is out on this desktop (6.8) the
            // cursor here is the sender's: nothing of it goes back.
            view.forwardsPointer = { [weak self] in
                ReceiverVideoView.ownMouseEnabled && self?.portal?.visiting != true
            }
            view.forwardsKeys = { [weak self] in
                ReceiverVideoView.ownKeyboardEnabled && self?.portal?.visiting != true
            }
            w.contentView = view
            w.isReleasedWhenClosed = false
            w.collectionBehavior.insert(.fullScreenPrimary)
            w.center()
            window = w
            observeFullscreenChoice(of: w)
            created = true
        }
        // Resizes keep the stream's shape; re-set on every show because a
        // reconnect can arrive with new dimensions in the same window.
        if receiver.videoSize != .zero { window?.contentAspectRatio = receiver.videoSize }
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        // Only a freshly built window takes the preference: an existing one
        // is already where the user put it, and toggling it mid-animation
        // would undo the transition.
        if created, fullscreenPreference.wantsFullscreen, let window {
            window.toggleFullScreen(nil)
        }
    }

    /// The stream stopped. A sender moving the session to a better transport
    /// can drop the old link a moment before the new one is adopted, so wait
    /// briefly before taking the window down: rebuilding it would replay the
    /// fullscreen transition, and a toggle during the old window's animation
    /// is refused.
    private func scheduleCloseWindow() {
        windowCloseTimer?.cancel()
        let timer = DispatchWorkItem { [weak self] in self?.closeWindow() }
        windowCloseTimer = timer
        DispatchQueue.main.asyncAfter(deadline: .now() + .seconds(2), execute: timer)
    }

    private func closeWindow() {
        windowCloseTimer?.cancel()
        windowCloseTimer = nil
        // Our own teardown is not the user's choice: stop listening first so
        // closing a fullscreen window doesn't record "windowed".
        stopObservingWindow()
        window?.close()
        window = nil
    }

    /// Remember the user's green-button choice for every future window. A
    /// user close drops the window before its fullscreen exit is reported;
    /// the panel's button then builds a fresh one with the preference.
    private func observeFullscreenChoice(of window: NSWindow) {
        let center = NotificationCenter.default
        let observe = { (name: Notification.Name, apply: @escaping @MainActor (ReceiverController) -> Void) in
            // Synchronous on .main: a close must stop observing before the
            // fullscreen exit it causes is delivered.
            center.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { if let self { apply(self) } }
            }
        }
        windowObservers = [
            observe(NSWindow.didEnterFullScreenNotification) { $0.fullscreenPreference.wantsFullscreen = true },
            observe(NSWindow.didExitFullScreenNotification) { $0.fullscreenPreference.wantsFullscreen = false },
            observe(NSWindow.willCloseNotification) {
                $0.stopObservingWindow()
                $0.window = nil
            },
        ]
    }

    private func stopObservingWindow() {
        windowObservers.forEach { NotificationCenter.default.removeObserver($0) }
        windowObservers = []
    }

    /// Windowed at ~70% of the screen; fullscreen returns here when the user
    /// leaves it.
    private func initialContentRect(video: CGSize) -> NSRect {
        let visible = NSScreen.screens.first?.visibleFrame.size
            ?? CGSize(width: 1440, height: 900)
        let size = video == .zero ? CGSize(width: 960, height: 600) : video
        let scale = min(0.7 * visible.width / size.width,
                        0.7 * visible.height / size.height, 1)
        return NSRect(x: 0, y: 0,
                      width: size.width * scale, height: size.height * scale)
    }

    // MARK: - Stay awake

    /// This Mac *is* the display while a sender streams — never let it doze,
    /// and wake it up when the stream starts. beginActivity only prevents
    /// *future* idle sleep; a spare Mac with no keyboard has usually gone
    /// dark by the time a sender connects, and frames into a black panel
    /// looked like nothing worked at all. Declaring user activity is what
    /// actually lights the display again.
    private func updateSleepAssertion(_ receiving: Bool) {
        if receiving, sleepActivity == nil {
            var assertionID = IOPMAssertionID(0)
            IOPMAssertionDeclareUserActivity(
                "OpenDisplay stream started" as CFString,
                kIOPMUserActiveLocal, &assertionID)
            sleepActivity = ProcessInfo.processInfo.beginActivity(
                options: [.idleDisplaySleepDisabled, .idleSystemSleepDisabled],
                reason: "OpenDisplay is receiving a display stream")
        } else if !receiving, let activity = sleepActivity {
            ProcessInfo.processInfo.endActivity(activity)
            sleepActivity = nil
        }
    }
}

// MARK: - Video view (AppKit sibling of the iOS VideoLayerView)

/// NSView hosting the AVSampleBufferDisplayLayer plus the local cursor-echo
/// layer. The sender hides the real cursor from capture and streams its
/// position/sprite on the control channel — without drawing it here the
/// extended desktop would have no visible pointer.
final class ReceiverVideoView: NSView {
    private weak var receiver: StreamReceiver?
    private let displayLayer: AVSampleBufferDisplayLayer
    private var videoSizeObserver: AnyCancellable?

    private let cursorLayer: CALayer = {
        let layer = CALayer()
        layer.isHidden = true
        layer.zPosition = 10
        // Position updates arrive at 120Hz — implicit animations would
        // smear the cursor behind every move.
        layer.actions = ["position": NSNull(), "contents": NSNull(),
                         "bounds": NSNull(), "hidden": NSNull()]
        return layer
    }()
    private var cursorNormSize = CGSize.zero
    private var cursorNorm = CGPoint(x: 0.5, y: 0.5)
    private var cursorVisible = false
    // The sender's pointer is out on this Mac's own desktop (PROTOCOL.md
    // 6.8): the real cursor shows it there, the sprite must not.
    private var pointerAway = false

    // This Mac's own mouse over the video (PROTOCOL.md 6.9).
    static let ownMouseKey = "forwardOwnMouse"
    static var ownMouseEnabled: Bool {
        UserDefaults.standard.object(forKey: ownMouseKey) as? Bool ?? true
    }
    /// Asked before every event; the controller says no while the portal
    /// is open the other way or the setting is off.
    var forwardsPointer: @MainActor () -> Bool = { false }
    private var forwarder = PointerForwarder()

    // ... and its keyboard while this window is key. Keystrokes cross the
    // connection in the clear: off the direct cable only when allowed.
    static let ownKeyboardKey = "forwardOwnKeyboard"
    static let keysOffCableKey = "forwardKeysOffCable"
    static var ownKeyboardEnabled: Bool {
        UserDefaults.standard.object(forKey: ownKeyboardKey) as? Bool ?? true
    }
    var forwardsKeys: @MainActor () -> Bool = { false }
    private var keyForwarder = KeyForwarder()
    private var keyCapture = KeyCapture()
    private let keyHint = KeyHintView()
    private var keyMonitor: Any?
    private var resignKeyObserver: NSObjectProtocol?
    private var pointerTracking: NSTrackingArea?
    private static let pixelsPerLine: Double = {
        let value = CGEventSource(stateID: .hidSystemState)?.pixelsPerLine ?? 10
        return value > 0 ? value : 10
    }()

    init(receiver: StreamReceiver) {
        self.receiver = receiver
        self.displayLayer = receiver.displayLayer
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.cgColor
        // AVSBDL aspect-fits internally (videoGravity) — give it full bounds.
        displayLayer.frame = bounds
        layer?.addSublayer(displayLayer)
        layer?.addSublayer(cursorLayer)

        receiver.onCursor = { [weak self] x, y, visible in
            self?.moveCursor(x: x, y: y, visible: visible)
        }
        receiver.onCursorImage = { [weak self] image, anchor, normSize in
            self?.setCursorSprite(image, anchor: anchor, normSize: normSize)
        }
        // Replay the sprite/position that arrived before this view existed —
        // the sender re-sends them only on change, so without this the
        // cursor stays invisible until it happens to change shape.
        if let sprite = receiver.cursorSprite {
            setCursorSprite(sprite.image, anchor: sprite.anchor, normSize: sprite.normSize)
        }
        let state = receiver.cursorState
        moveCursor(x: state.x, y: state.y, visible: state.visible)
        // videoSize arrives after the format description — re-fit the layers.
        videoSizeObserver = receiver.$videoSize
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _ in self?.needsLayout = true }

        // The shared perf HUD (same as iOS), toggled by "showAnalytics".
        // Sized with autoresizing, not Auto Layout: an NSHostingView reports
        // its SwiftUI content's intrinsic size, and pinned edge-to-edge with
        // required constraints that size drove the *window*, which collapsed
        // to 0 × titlebar with the HUD hidden. Springs and struts never feed
        // back into the window, on any macOS the app supports.
        let overlay = OverlayHostingView(rootView: ReceiverPerfOverlay(receiver: receiver))
        overlay.frame = bounds
        overlay.autoresizingMask = [.width, .height]
        addSubview(overlay)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: blankCursor)
    }

    // MARK: This Mac's mouse on the stream

    // A display takes the click that also brings its window forward.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if pointerTracking == nil {
            // Hover reaches the sender whether or not this app is in front,
            // as it would on a monitor.
            // Leaving it also gives the keyboard back to this Mac.
            let area = NSTrackingArea(rect: .zero,
                                      options: [.mouseMoved, .mouseEnteredAndExited,
                                                .activeAlways, .inVisibleRect],
                                      owner: self, userInfo: nil)
            addTrackingArea(area)
            pointerTracking = area
        }
    }

    override func mouseMoved(with event: NSEvent) { forward(.move, event) }
    // Keys held through the window come up on the other Mac: from here on
    // they are this Mac's (KeyCapture). Full screen has no outside.
    override func mouseExited(with event: NSEvent) { releaseKeys() }
    override func mouseDown(with event: NSEvent) { forward(.down, event) }
    override func rightMouseDown(with event: NSEvent) { forward(.down, event) }
    override func otherMouseDown(with event: NSEvent) { forward(.down, event) }
    override func mouseDragged(with event: NSEvent) { forward(.drag, event) }
    override func rightMouseDragged(with event: NSEvent) { forward(.drag, event) }
    override func otherMouseDragged(with event: NSEvent) { forward(.drag, event) }
    override func mouseUp(with event: NSEvent) { forward(.up, event) }
    override func rightMouseUp(with event: NSEvent) { forward(.up, event) }
    override func otherMouseUp(with event: NSEvent) { forward(.up, event) }

    override func scrollWheel(with event: NSEvent) {
        guard let receiver, mayForward(event) else { return }
        let wheel = PointerForwarder.Wheel(
            dx: Double(event.scrollingDeltaX), dy: Double(event.scrollingDeltaY),
            precise: event.hasPreciseScrollingDeltas,
            phase: Self.phase(event.phase), momentum: Self.phase(event.momentumPhase),
            flags: UInt64(event.modifierFlags.rawValue))
        send(forwarder.wheel(wheel, mode: mode(of: receiver), pixelsPerLine: Self.pixelsPerLine),
             to: receiver)
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        super.viewWillMove(toWindow: newWindow)
        releaseKeys()
        if let monitor = keyMonitor { NSEvent.removeMonitor(monitor) }
        keyMonitor = nil
        if let observer = resignKeyObserver { NotificationCenter.default.removeObserver(observer) }
        resignKeyObserver = nil
        if newWindow == nil { releasePointer() }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard let window else { return }
        // A local monitor, not keyDown: it sees the keys before the menu's
        // shortcuts and the input method, and the key-up of a Command
        // shortcut, which AppKit never hands a view.
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged]) {
            [weak self] event in
            guard let self else { return event }
            return self.forwardKey(event) ? nil : event
        }
        // Whatever is held when the window loses the keyboard comes up on
        // the other Mac too.
        resignKeyObserver = NotificationCenter.default.addObserver(
            forName: NSWindow.didResignKeyNotification, object: window, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.releaseKeys() }
        }
    }

    /// Sends a key of this window to the sender, or keeps it from both
    /// Macs (Command-Shift-Escape). False leaves it to this Mac: another
    /// window, the pointer outside a windowed video, paused, a sender that
    /// does not take keys, the setting, or a session off the cable that may
    /// not carry them.
    private func forwardKey(_ event: NSEvent) -> Bool {
        guard event.window === window, let window,
              !PortalInjector.posted(event), let receiver else { return false }
        let kind: KeyForwarder.Event.Kind
        switch event.type {
        case .keyDown: kind = .down
        case .keyUp: kind = .up
        default: kind = .flags
        }
        // isARepeat raises for anything but a key event.
        let key = KeyForwarder.Event(kind: kind, keyCode: event.keyCode,
                                     isRepeat: kind == .down && event.isARepeat,
                                     flags: UInt64(event.modifierFlags.rawValue))
        let context = KeyCapture.Context(
            allowed: forwardsKeys() && receiver.senderTakesKey
                && (receiver.sessionOnDirectCable || Self.keysOffCableAllowed),
            windowIsKey: window.isKeyWindow,
            pointerOverVideo: bounds.contains(convert(window.mouseLocationOutsideOfEventStream, from: nil)),
            fullScreen: window.styleMask.contains(.fullScreen))
        switch keyCapture.decide(key, context, now: ProcessInfo.processInfo.systemUptime) {
        case .forward(let hint):
            if let hint { keyHint.show(hint, in: self) }
            for message in keyForwarder.key(key) {
                receiver.sendKey(message, allowOffCable: Self.keysOffCableAllowed)
            }
            return true
        case .swallow(let hint):
            // Pausing lets go of the Command and Shift that went over.
            releaseKeys()
            if let hint { keyHint.show(hint, in: self) }
            return true
        case .local:
            releaseKeys()
            return false
        }
    }

    private static var keysOffCableAllowed: Bool {
        UserDefaults.standard.bool(forKey: keysOffCableKey)
    }

    private func releaseKeys() {
        guard keyForwarder.holdsKeys else { return }
        let released = keyForwarder.releaseAll()
        // Ups go out even if forwarding just turned off: the presses did.
        for message in released { receiver?.sendKey(message, allowOffCable: true) }
    }

    private func forward(_ kind: PointerForwarder.Mouse.Kind, _ event: NSEvent) {
        guard let receiver, mayForward(event), let rect = videoRect() else { return }
        let point = convert(event.locationInWindow, from: nil)
        // Video space is y down, the view y up.
        let at = CGPoint(x: (point.x - rect.minX) / rect.width,
                         y: (rect.maxY - point.y) / rect.height)
        let mouse = PointerForwarder.Mouse(
            kind: kind, buttonNumber: kind == .move ? 0 : event.buttonNumber, at: at,
            clicks: kind == .down || kind == .up ? event.clickCount : 1,
            flags: UInt64(event.modifierFlags.rawValue))
        send(forwarder.mouse(mouse, mode: mode(of: receiver)), to: receiver)
    }

    /// Not what PortalInjector posted for the sender's own mouse (6.8), and
    /// the controller agrees. Turned off mid-press, it lets go first.
    private func mayForward(_ event: NSEvent) -> Bool {
        guard !PortalInjector.posted(event) else { return false }
        guard forwardsPointer() else {
            releasePointer()
            return false
        }
        return true
    }

    private func releasePointer() {
        guard forwarder.holdsButtons, let receiver else { return }
        send(forwarder.releaseAll(mode: mode(of: receiver)), to: receiver)
    }

    private func mode(of receiver: StreamReceiver) -> PointerForwarder.Mode {
        receiver.senderTakesPointer ? .pointer : .touch
    }

    private func send(_ messages: [PointerForwarder.Outgoing], to receiver: StreamReceiver) {
        for message in messages {
            switch message {
            case .pointer(let input): receiver.sendPointer(input)
            case .scroll(let input): receiver.sendPointerScroll(input)
            case .touch(let phase, let x, let y): receiver.sendTouch(phase: phase, x: x, y: y)
            case .legacyScroll(let dx, let dy): receiver.sendScroll(dx: dx, dy: dy)
            }
        }
    }

    private static func phase(_ phase: NSEvent.Phase) -> PointerForwarder.Phase {
        if phase.contains(.began) { return .began }
        if phase.contains(.changed) { return .changed }
        if phase.contains(.ended) { return .ended }
        if phase.contains(.cancelled) { return .cancelled }
        if phase.contains(.mayBegin) { return .mayBegin }
        if phase.contains(.stationary) { return .stationary }
        return .none
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        displayLayer.frame = bounds
        updateCursorLayout()
        CATransaction.commit()
    }

    /// Where the input portal sits: the video and its screen in global
    /// display coordinates (y down, as CGEvent uses). Nil while the window
    /// shows nothing.
    func portalGeometry() -> PortalVisit.Geometry? {
        guard let window, window.isVisible, !window.isMiniaturized,
              let screen = window.screen?.frame, let rect = videoRect(),
              let primaryHeight = NSScreen.screens.first?.frame.height else { return nil }
        func flipped(_ cocoa: CGRect) -> CGRect {
            CGRect(x: cocoa.minX, y: primaryHeight - cocoa.maxY,
                   width: cocoa.width, height: cocoa.height)
        }
        return PortalVisit.Geometry(
            video: flipped(window.convertToScreen(convert(rect, to: nil))),
            screen: flipped(screen),
            fullscreen: window.styleMask.contains(.fullScreen))
    }

    func setPointerAway(_ away: Bool) {
        pointerAway = away
        moveCursor(x: cursorNorm.x, y: cursorNorm.y, visible: cursorVisible)
    }

    /// Aspect-fit rect of the video inside the view (same math as iOS).
    private func videoRect() -> CGRect? {
        guard let video = receiver?.videoSize, video != .zero,
              bounds.width > 0, bounds.height > 0 else { return nil }
        let scale = min(bounds.width / video.width, bounds.height / video.height)
        let size = CGSize(width: video.width * scale, height: video.height * scale)
        return CGRect(x: (bounds.width - size.width) / 2,
                      y: (bounds.height - size.height) / 2,
                      width: size.width, height: size.height)
    }

    private func moveCursor(x: Double, y: Double, visible: Bool) {
        cursorNorm = CGPoint(x: x, y: y)
        cursorVisible = visible
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        cursorLayer.isHidden = !visible || cursorLayer.contents == nil || pointerAway
        updateCursorLayout()
        CATransaction.commit()
    }

    private func setCursorSprite(_ image: CGImage, anchor: CGPoint, normSize: CGSize) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        cursorLayer.contents = image
        // The wire anchor is the hotspot from the image's TOP-left; AppKit
        // layer unit coords run bottom-up — flip y once here.
        cursorLayer.anchorPoint = CGPoint(x: anchor.x, y: 1 - anchor.y)
        cursorNormSize = normSize
        cursorLayer.isHidden = !cursorVisible || pointerAway
        updateCursorLayout()
        CATransaction.commit()
    }

    private func updateCursorLayout() {
        guard let rect = videoRect(), cursorNormSize != .zero else { return }
        cursorLayer.bounds = CGRect(x: 0, y: 0,
                                    width: cursorNormSize.width * rect.width,
                                    height: cursorNormSize.height * rect.height)
        // Video-space y grows downward, view coords grow upward — flip.
        cursorLayer.position = CGPoint(x: rect.minX + cursorNorm.x * rect.width,
                                       y: rect.maxY - cursorNorm.y * rect.height)
    }
}

// MARK: - Performance overlay host

// This Mac's own pointer over the video reads as a second, dead cursor on
// what acts as a monitor — blank it there. The streamed sender cursor
// (cursorLayer) is the pointer that matters. File-scope so both the video
// view and the overlay above it use the same cursor.
private let blankCursor: NSCursor = {
    let size = NSSize(width: 1, height: 1)
    let image = NSImage(size: size)
    image.lockFocus()
    NSColor.clear.set()
    NSRect(origin: .zero, size: size).fill()
    image.unlockFocus()
    return NSCursor(image: image, hotSpot: .zero)
}()

/// The shared PerfOverlay pinned to the bottom of the video, driven by the
/// same "showAnalytics" default the iOS app uses (toggled in the panel).
struct ReceiverPerfOverlay: View {
    @ObservedObject var receiver: StreamReceiver
    @AppStorage("showAnalytics") private var showAnalytics = false

    var body: some View {
        if showAnalytics {
            VStack {
                Spacer()
                PerfOverlay(stats: receiver.perf, videoSize: receiver.videoSize)
                    .padding(.bottom, 10)
            }
            .allowsHitTesting(false)
        }
    }
}

/// Full-bleed, non-interactive layer above the video. Subclassed only so the
/// blank-cursor rect covers the HUD area too.
/// The short note over the video that says where typing goes (KeyCapture):
/// shown when the keys start going to the other Mac and on Command-Shift-
/// Escape, then fades. Never takes a click: those belong to the stream.
private final class KeyHintView: NSView {
    private let label = NSTextField(labelWithString: "")
    private var fade: DispatchWorkItem?

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.withAlphaComponent(0.75).cgColor
        layer?.cornerRadius = 9
        alphaValue = 0
        label.font = .systemFont(ofSize: 13, weight: .medium)
        label.textColor = .white
        addSubview(label)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func show(_ hint: KeyCapture.Hint, in host: NSView) {
        label.stringValue = switch hint {
        case .typingThere: "Typing goes to the other Mac  ·  ⌘⇧⎋ to type on this Mac"
        case .typingHere: "Typing stays on this Mac  ·  ⌘⇧⎋ to type on the other Mac"
        }
        if superview !== host { host.addSubview(self) }   // last: above the video and HUD
        let text = label.fittingSize
        let size = NSSize(width: text.width + 28, height: text.height + 14)
        frame = NSRect(x: ((host.bounds.width - size.width) / 2).rounded(),
                       y: (host.bounds.height - size.height - 28).rounded(),
                       width: size.width, height: size.height)
        label.frame = NSRect(x: 14, y: 7, width: text.width, height: text.height)
        fade?.cancel()
        alphaValue = 1
        let work = DispatchWorkItem { [weak self] in
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0.4
                self?.animator().alphaValue = 0
            }
        }
        fade = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.5, execute: work)
    }
}

private final class OverlayHostingView: NSHostingView<ReceiverPerfOverlay> {
    required init(rootView: ReceiverPerfOverlay) {
        super.init(rootView: rootView)
    }

    @MainActor required dynamic init?(coder: NSCoder) {
        fatalError("not used")
    }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: blankCursor)
    }

    // Clicks and scrolls go through to the video beneath.
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

private struct PanelSize {
    let width: Int
    let height: Int
}
