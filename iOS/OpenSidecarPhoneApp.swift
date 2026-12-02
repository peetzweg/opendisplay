import SwiftUI
import VideoToolbox
import AVFoundation
import UIKit
import Combine

/// "iPad" or "iPhone" — so UI copy names the device the user is holding.
let deviceKind = UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"

/// Landing page — hosts the Mac app download and explains the two-app setup.
let macAppURL = URL(string: "https://opendisplay.app/")!

@main
struct OpenSidecarPhoneApp: App {
    init() {
        // The Metal renderer is the default: it draws into a wide-colour layer
        // and shows the Mac's Display P3 desktop exactly, at the same 120 Hz
        // and latency as the system video layer (tools/hz120/README.md). A
        // value the user saved still wins; registered before any view reads it.
        UserDefaults.standard.register(defaults: ["metalRenderer": true])
    }

    var body: some Scene {
        WindowGroup {
            ReceiverScreen()
        }
    }
}

// MARK: - Shake to open settings

extension Notification.Name {
    static let deviceDidShake = Notification.Name("deviceDidShake")
}

extension UIWindow {
    open override func motionEnded(_ motion: UIEvent.EventSubtype, with event: UIEvent?) {
        if motion == .motionShake {
            NotificationCenter.default.post(name: .deviceDidShake, object: nil)
        }
        super.motionEnded(motion, with: event)
    }
}

// MARK: - Root screen

struct ReceiverScreen: View {
    @StateObject private var model = ReceiverModel()
    @StateObject private var versionGate = VersionGate()
    @State private var showSettings = false
    @State private var showOnboarding = false
    @State private var nagDismissed = false
    @Environment(\.scenePhase) private var scenePhase
    @AppStorage("showAnalytics") private var showAnalytics = false
    @AppStorage("metalRenderer") private var metalRenderer = true
    // First-run onboarding (issue #49): explain the Mac app is required.
    // Shown until either the user dismisses it or the device connects once.
    @AppStorage("hasConnectedBefore") private var hasConnectedBefore = false
    @AppStorage("onboardingDismissed") private var onboardingDismissed = false

    // Streaming = connected and the video format is known.
    private var isStreaming: Bool {
        model.receiver.connected && model.receiver.videoSize != .zero
    }

    // Below the force floor → present the blocking gate (issue #135). The
    // fullScreenCover binding's setter is a no-op so the user can't dismiss it.
    private var requiredUpdate: VersionGate.Update? {
        if case let .required(update) = versionGate.status { return update }
        return nil
    }

    // Soft nag: shown once per launch, dismissible.
    private var recommendedUpdate: VersionGate.Update? {
        if case let .recommended(update) = versionGate.status, !nagDismissed { return update }
        return nil
    }

    var body: some View {
        // Kept for its layout (fill the window, top-leading); the panel size
        // comes from WindowObserver below, not from the proxy.
        GeometryReader { _ in
            ZStack {
                if isStreaming {
                    Color.black.ignoresSafeArea()
                    VideoLayerView(displayLayer: model.receiver.displayLayer,
                                   receiver: model.receiver,
                                   useMetal: metalRenderer)
                        .id(metalRenderer)   // rebuild the layer tree on toggle
                        .ignoresSafeArea()
                    if showAnalytics {
                        VStack {
                            Spacer()
                            PerfOverlay(stats: model.receiver.perf,
                                        videoSize: model.receiver.videoSize)
                                .padding(.bottom, 10)
                        }
                        .allowsHitTesting(false)   // never block touch input
                    }
                } else {
                    IdleView(receiver: model.receiver, showSettings: $showSettings)
                }
            }
            // The window, not this view: a sheet, the keyboard or the
            // hidden status bar change the view's frame but not the panel.
            .background(WindowObserver { model.updatePanel(window: $0) })
            .sheet(isPresented: $showOnboarding) {
                OnboardingView { onboardingDismissed = true }
            }
        }
        .ignoresSafeArea(edges: isStreaming ? .all : [])
        .statusBarHidden(isStreaming)
        .systemOverlaysHidden(isStreaming)
        .sheet(isPresented: $showSettings) {
            SettingsView(receiver: model.receiver)
        }
        // Below the force floor → blocking gate. Setter is a no-op: the user
        // cannot dismiss it, only update.
        .fullScreenCover(item: Binding(get: { requiredUpdate }, set: { _ in })) { update in
            UpdateRequiredView(update: update)
        }
        // At/above the floor but behind the recommended version → soft nag.
        .alert("Update available",
               isPresented: Binding(get: { recommendedUpdate != nil },
                                    set: { if !$0 { nagDismissed = true } })) {
            Button("Update") {
                if let update = recommendedUpdate { UIApplication.shared.open(update.url) }
            }
            Button("Later", role: .cancel) { nagDismissed = true }
        } message: {
            if let update = recommendedUpdate { Text(update.message) }
        }
        .task { await versionGate.check() }
        // Merge the connected Mac's compatibility signal into the same gate.
        .onReceive(model.receiver.$peerSignal) { versionGate.applyPeer($0) }
        .onReceive(NotificationCenter.default.publisher(for: .deviceDidShake)) { _ in
            showSettings = true
        }
        .onChange(of: scenePhase) { phase in
            Log.info("scenePhase -> \(String(describing: phase))")
            switch phase {
            case .active: model.sceneDidActivate()
            case .background: model.sceneDidBackground()
            default: break
            }
        }
        // The deliberate "screen off" signal: locking the device makes
        // protected data unavailable (a plain app switch doesn't). This is
        // what separates "put the iPhone to sleep — end the session now"
        // from "peeked at a message — keep the session alive".
        .onReceive(NotificationCenter.default.publisher(
            for: UIApplication.protectedDataWillBecomeUnavailableNotification)) { _ in
            Log.info("protected data will become unavailable (device locking)")
            model.deviceWillLock()
        }
        .onReceive(NotificationCenter.default.publisher(
            for: UIApplication.protectedDataDidBecomeAvailableNotification)) { _ in
            Log.info("protected data available again (device unlocked)")
            model.deviceDidUnlock()
        }
        // Swiping the app away in the switcher (while we're still running)
        // grants a ~5s notice — enough for a clean goodbye so the Mac ends
        // the session at once. A kill without notice is covered Mac-side:
        // dead apps stop accepting redials, so the silence grace fires.
        .onReceive(NotificationCenter.default.publisher(
            for: UIApplication.willTerminateNotification)) { _ in
            model.appWillTerminate()
        }
        .onChange(of: model.receiver.connected) { isConnected in
            // The first valid connection retires the onboarding hint for good.
            if isConnected {
                hasConnectedBefore = true
                showOnboarding = false
            }
        }
        .onAppear {
            UIApplication.shared.isIdleTimerDisabled = true
            model.start()
            // Show the first-run hint unless the device has connected before
            // or the user already dismissed it.
            if !hasConnectedBefore && !onboardingDismissed {
                showOnboarding = true
            }
        }
    }
}

// MARK: - Idle view (no Mac connected) — regular iOS look, follows light/dark

struct IdleView: View {
    @ObservedObject var receiver: StreamReceiver
    @Binding var showSettings: Bool

    var body: some View {
        VStack(spacing: 28) {
            Spacer()

            Image("AppLogo")
                .resizable()
                .scaledToFit()
                .frame(width: 132)

            VStack(spacing: 6) {
                Text("OpenDisplay")
                    .font(.largeTitle.bold())
                HStack(spacing: 8) {
                    Circle()
                        .fill(receiver.connected ? Color.green : Color.orange)
                        .frame(width: 8, height: 8)
                    Text(receiver.status)
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
            }

            VStack(alignment: .leading, spacing: 14) {
                HintRow("Plug in the USB cable and open OpenDisplay on your computer",
                        systemImage: "cable.connector")
                HintRow("Or pick this \(deviceKind) under WiFi in OpenDisplay on your computer",
                        systemImage: "wifi")
                HintRow("Keep this app open. Streaming starts automatically.",
                        systemImage: "play.circle")
            }
            .font(.subheadline)
            .padding(20)
            .frame(maxWidth: 420, alignment: .leading)
            .background(Color(.secondarySystemBackground),
                        in: RoundedRectangle(cornerRadius: 16))

            Spacer()

            Button {
                showSettings = true
            } label: {
                Label("Settings & Help", systemImage: "gearshape")
            }
            .buttonStyle(.bordered)

            Text("Tip: shake the \(deviceKind) to open settings anytime")
                .font(.footnote)
                .foregroundStyle(.tertiary)
                .padding(.bottom, 8)
        }
        .padding()
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color(.systemBackground))
    }
}

/// One hint line: the symbol centered in a fixed-width column, so every
/// row's text starts at the same edge whatever the symbol's width, and the
/// text wraps instead of truncating.
struct HintRow: View {
    let text: String
    let systemImage: String
    @ScaledMetric(relativeTo: .subheadline) private var iconWidth: CGFloat = 24

    init(_ text: String, systemImage: String) {
        self.text = text
        self.systemImage = systemImage
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: systemImage)
                .frame(width: iconWidth)
            Text(text)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

// MARK: - First-run onboarding (the Mac app is required to connect)

/// Shown on first launch / while the device has never connected: OpenDisplay
/// is two apps, and the iOS side is useless without the Mac app running.
struct OnboardingView: View {
    @Environment(\.dismiss) private var dismiss
    let onClose: () -> Void

    var body: some View {
        AdaptiveNavigation {
            ScrollView {
                VStack(spacing: 28) {
                    Image(systemName: "laptopcomputer.and.iphone")
                        .font(.system(size: 56, weight: .light))
                        .foregroundStyle(.tint)
                        .padding(.top, 24)

                    VStack(spacing: 10) {
                        Text("One more app to go")
                            .font(.title2.bold())
                            .multilineTextAlignment(.center)
                        Text("OpenDisplay turns this \(deviceKind) into a second screen for your Mac. It needs the **OpenDisplay Mac app** running on a Mac connected by the same USB cable or on the same WiFi network.")
                            .font(.body)
                            .foregroundStyle(.secondary)
                            .multilineTextAlignment(.center)
                            .fixedSize(horizontal: false, vertical: true)
                    }

                    VStack(alignment: .leading, spacing: 14) {
                        HintRow("Install the OpenDisplay Mac app on your Mac", systemImage: "1.circle.fill")
                        HintRow("Connect the \(deviceKind) by USB, or join the same WiFi", systemImage: "2.circle.fill")
                        HintRow("Keep this app open. Streaming starts automatically.", systemImage: "3.circle.fill")
                    }
                    .font(.subheadline)
                    .padding(20)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color(.secondarySystemBackground),
                                in: RoundedRectangle(cornerRadius: 16))

                    Link(destination: macAppURL) {
                        Label("Get the Mac app", systemImage: "arrow.down.circle")
                            .font(.headline)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 6)
                    }
                    .buttonStyle(.borderedProminent)

                    Text("You can find this link again anytime in Settings — shake the \(deviceKind) to open it.")
                        .font(.footnote)
                        .foregroundStyle(.tertiary)
                        .multilineTextAlignment(.center)
                }
                .padding()
            }
            .navigationTitle("Welcome")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Close") {
                        onClose()
                        dismiss()
                    }
                }
            }
        }
    }
}

// MARK: - Settings / help sheet

struct SettingsView: View {
    @ObservedObject var receiver: StreamReceiver
    @Environment(\.dismiss) private var dismiss
    @AppStorage("showAnalytics") private var showAnalytics = false
    @AppStorage("metalRenderer") private var metalRenderer = true
    @AppStorage(VideoLayerView.VideoView.actionsButtonKey) private var actionsButton = true
    @AppStorage(VideoLayerView.VideoView.oneFingerScrollKey) private var oneFingerScroll = true
    @AppStorage(InputCaptureEngine.pencilStartsScrollingKey) private var pencilStartsScrolling = false
    // Set once the user tapped "Rate on the App Store": the row is an
    // invitation, not a permanent fixture.
    @AppStorage("rateAppTapped") private var rateAppTapped = false
    @Environment(\.openURL) private var openURL

    private var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "dev"
    }

    var body: some View {
        AdaptiveNavigation {
            Form {
                if !rateAppTapped {
                    Section {
                        Button {
                            // Hide only once the App Store actually opened
                            // (it can be restricted by Screen Time).
                            openURL(AppStore.reviewURL) { accepted in
                                if accepted { rateAppTapped = true }
                            }
                        } label: {
                            Label("Rate OpenDisplay on the App Store", systemImage: "star")
                        }
                    }
                }

                Section("Status") {
                    LabeledRow("Listening", value: "Port 9000")
                    LabeledRow("Connection",
                               value: receiver.connected ? "Connected" : "Waiting for a computer")
                    if receiver.videoSize != .zero {
                        LabeledRow("Stream",
                                   value: "\(Int(receiver.videoSize.width))×\(Int(receiver.videoSize.height)) @ \(receiver.fps) fps")
                    }
                }

                Section {
                    // Isolated from the receiver: the Status section above
                    // re-renders on every stream update, and a TextField that
                    // rebuilds mid-tap loses focus (the "tap twice to edit"
                    // bug). This subview owns its focus and doesn't observe
                    // the receiver, so it survives those rebuilds.
                    DeviceNameField { receiver.setServiceName($0) }
                } header: {
                    Text("Name")
                } footer: {
                    Text("Shown in the WiFi list of OpenDisplay on your computer. iOS hides this \(deviceKind)'s real name from apps, so set it here once.")
                }

                Section {
                    Toggle("One-finger drag scrolls", isOn: $oneFingerScroll)
                    Toggle("Mac actions button", isOn: $actionsButton)
                } header: {
                    Text("Touch")
                } footer: {
                    Text("One-finger drag scrolls like a touchscreen; hold still first to select or drag. Off, one finger moves and drags the pointer like a mouse. The actions button opens Mission Control, App Exposé, Show Desktop, Apps, Spotlight and Spaces; drag it to any edge.")
                }

                Section {
                    Toggle("Start in Scroll mode", isOn: $pencilStartsScrolling)
                } header: {
                    Text("Apple Pencil")
                } footer: {
                    Text("Squeeze Apple Pencil Pro to switch between Draw mode (draw, select and drag with pressure and tilt) and Scroll mode (drag scrolls, tap clicks, hold still then drag to select). Double-tap to switch to the eraser and back. Takes effect the next time the display connects.")
                }

                Section {
                    Toggle("Metal renderer (P3 colour)", isOn: $metalRenderer)
                } header: {
                    Text("Display")
                } footer: {
                    Text("On: frames are drawn with Metal into a wide-colour layer, so this \(deviceKind) shows your Mac's colours exactly, including Display P3, at up to 120 Hz, and the overlay can show true on-glass latency. Off: the system video layer, limited to sRGB colours. Changing it reconnects to the Mac.")
                }

                Section {
                    Toggle("Performance overlay", isOn: $showAnalytics)
                } header: {
                    Text("Analytics")
                } footer: {
                    Text("The overlay shows FPS, bitrate, frame timing, stalls, and latency graphs at the bottom of the screen while streaming.")
                }

                Section {
                    Button("Open iOS Settings for OpenDisplay") {
                        if let url = URL(string: UIApplication.openSettingsURLString) {
                            UIApplication.shared.open(url)
                        }
                    }
                } header: {
                    Text("Permissions")
                } footer: {
                    Text("WiFi mode needs Local Network access. If your computer can't find this \(deviceKind), enable it under Settings → Privacy & Security → Local Network → OpenDisplay. USB mode works without it.")
                }

                Section {
                    NavigationLink {
                        DiagnosticsLogView()
                    } label: {
                        Label("Connection log", systemImage: "doc.text.magnifyingglass")
                    }
                } header: {
                    Text("Diagnostics")
                } footer: {
                    Text("What this \(deviceKind) saw while connecting: sessions, restarts, decoder trouble. No screen content and nothing leaves the \(deviceKind) unless you share it. Attach it to a GitHub issue if a connection won't come up.")
                }

                Section {
                    Label("USB: plug in the cable and open OpenDisplay on your computer. It connects through the wire on its own (lowest latency).",
                          systemImage: "cable.connector")
                    Label("WiFi: both devices on the same network, then pick this \(deviceKind) in OpenDisplay on your computer.",
                          systemImage: "wifi")
                    Label("Rotate the \(deviceKind) for a vertical second monitor.",
                          systemImage: "rotate.right")
                    Label("Touch: tap to click, drag to drag, two-finger pan to scroll.",
                          systemImage: "hand.tap")
                } header: {
                    Text("How to connect")
                }

                Section {
                    Link(destination: macAppURL) {
                        Label("Get the Mac app", systemImage: "arrow.down.circle")
                    }
                } footer: {
                    Text("OpenDisplay needs the Mac app running on a Mac on the same cable or WiFi network. Download it here if you haven't yet.")
                }

                Section("About") {
                    LabeledRow("Version", value: version)
                    Link(destination: URL(string: "https://opendisplay.app")!) {
                        Label("OpenDisplay.app", systemImage: "globe")
                    }
                    Link(destination: URL(string: "https://github.com/peetzweg/opendisplay")!) {
                        Label("GitHub: peetzweg/opendisplay", systemImage: "link")
                    }
                    Link(destination: URL(string: "https://ko-fi.com/peetzweg")!) {
                        Label("Support OpenDisplay on Ko-fi", systemImage: "cup.and.saucer")
                    }
                    // Permanent counterpart of the one-time row at the top.
                    Link(destination: AppStore.reviewURL) {
                        Label("Rate on the App Store", systemImage: "star")
                    }
                }
            }
            .navigationTitle("OpenDisplay")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}

/// `NavigationStack` where it exists (iOS 16), a single-column
/// `NavigationView` on the iOS 15 floor. Both sheets here are one level deep,
/// so the two behave the same; this keeps the modern API where it is available.
struct AdaptiveNavigation<Content: View>: View {
    @ViewBuilder var content: () -> Content
    var body: some View {
        if #available(iOS 16, *) {
            NavigationStack { content() }
        } else {
            NavigationView { content() }
                .navigationViewStyle(.stack)
        }
    }
}

/// `LabeledContent` where it exists (iOS 16, with its VoiceOver pairing of
/// label and value); the equivalent HStack on the iOS 15 floor.
struct LabeledRow: View {
    let title: String
    let value: String
    init(_ title: String, value: String) { self.title = title; self.value = value }
    var body: some View {
        if #available(iOS 16, *) {
            LabeledContent(title, value: value)
        } else {
            HStack {
                Text(title)
                Spacer()
                Text(value)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.trailing)
            }
            .accessibilityElement(children: .combine)
        }
    }
}

extension View {
    /// Hide the home indicator while streaming. `persistentSystemOverlays`
    /// is iOS 16; on iOS 15 the indicator simply stays, which is what the
    /// app did before it existed.
    @ViewBuilder
    func systemOverlaysHidden(_ hidden: Bool) -> some View {
        if #available(iOS 16, *) {
            persistentSystemOverlays(hidden ? .hidden : .automatic)
        } else {
            self
        }
    }
}

/// The device-name editor, deliberately kept out of any high-frequency
/// @ObservedObject so streaming updates can't rebuild it and steal focus.
private struct DeviceNameField: View {
    @AppStorage("deviceName") private var deviceName = UIDevice.current.name
    @FocusState private var focused: Bool
    let onChange: (String) -> Void

    var body: some View {
        TextField("Device name", text: $deviceName)
            .textInputAutocapitalization(.words)
            .autocorrectionDisabled()
            .focused($focused)
            .onChange(of: deviceName) { name in onChange(name) }
    }
}

// MARK: - Model

@MainActor
final class ReceiverModel: ObservableObject {
    let receiver: StreamReceiver
    private let decodesHEVC: Bool
    private var started = false
    private var cancellables = Set<AnyCancellable>()

    init() {
        // Offer HEVC wherever the hardware decodes it (A9 and later; the A8/A8X
        // iPads stay on H.264). Panels here fit H.264's raster anyway, so HEVC
        // buys quality per bit, which matters most over WiFi.
        var decodesHEVC = VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC)
        #if DEBUG
        // The simulator has no hardware decoder; -forceHEVCOffer YES exercises
        // the HEVC receive path there with software decode.
        if UserDefaults.standard.bool(forKey: "forceHEVCOffer") { decodesHEVC = true }
        #endif
        self.decodesHEVC = decodesHEVC
        receiver = StreamReceiver(displayLayer: AVSampleBufferDisplayLayer(),
                                  deviceKind: deviceKind,
                                  fallbackServiceName: UIDevice.current.name)
        // Touch passthrough: ask the Mac where its debug-Chrome tabs are; and
        // a P3 stream when the Metal renderer (the view confirms it later).
        receiver.helloFeatures = VideoLayerView.helloFeatures(
            metal: UserDefaults.standard.bool(forKey: "metalRenderer"))
        // Seed with the whole screen in landscape; the view replaces it with
        // its window size on first layout, before any Mac connects.
        let native = UIScreen.main.nativeBounds.size   // portrait pixels
        applyPanel(pixelsWide: Int(max(native.width, native.height)),
                   pixelsHigh: Int(min(native.width, native.height)),
                   scale: Double(UIScreen.main.nativeScale),
                   displayMaxFrameRate: UIScreen.main.maximumFramesPerSecond)
        if let budget = DecodeBudget.maxPixelsPerSecond(model: DecodeBudget.currentModel) {
            receiver.setDecodeBudget(maxPixelsPerSecond: budget)
        }
        let savedName = UserDefaults.standard.string(forKey: "deviceName")
        receiver.serviceName = (savedName?.isEmpty == false) ? savedName! : UIDevice.current.name
        receiver.objectWillChange
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _ in self?.objectWillChange.send() }
            .store(in: &cancellables)
    }

    /// The window this app renders into, kept to re-read on activation.
    private weak var panelWindow: UIWindow?

    /// Announce the window this app renders into. A rotation, a fold or
    /// unfold (iPhone Duo) and a multitasking resize all land here, so the
    /// Mac always builds its virtual display for what is on screen.
    func updatePanel(window: UIWindow) {
        panelWindow = window
        // The window's own screen: an iPhone Duo's outer and inner screens
        // differ in size, and may in refresh rate. nativeScale, not scale:
        // the Plus phones render at 3x and downsample, and the Mac should
        // size for the pixels the panel actually has.
        // A background scene is laid out for the app switcher's snapshot,
        // possibly in another orientation; nobody sees it, so the Mac keeps
        // its desktop. sceneDidActivate re-reads the window on return.
        guard let scene = window.windowScene,
              scene.activationState != .background,
              scene.activationState != .unattached else { return }
        let screen = scene.screen
        guard let panel = ReceiverPanelGeometry(window: window.bounds.size,
                                                screen: screen.bounds.size,
                                                nativePixels: screen.nativeBounds.size,
                                                nativeScale: screen.nativeScale)
        else { return }
        applyPanel(pixelsWide: panel.pixelsWide, pixelsHigh: panel.pixelsHigh,
                   scale: panel.scale, displayMaxFrameRate: screen.maximumFramesPerSecond)
    }

    private func applyPanel(pixelsWide w: Int, pixelsHigh h: Int, scale: Double,
                            displayMaxFrameRate: Int) {
        // HEVC is bounded by the window in either orientation, so a large
        // mirrored Mac display is scaled to what this window can show
        // instead of sent in full.
        let longSide = max(w, h)
        let limitsChanged = receiver.setDecodeLimits(
            maxEncodeWide: nil, maxEncodeHigh: nil,
            hevc: decodesHEVC
                // Up to the panel's own rate: 120 on a ProMotion screen, so the
                // Mac streams what the panel can show. Never below the 60 every
                // receiver accepted before.
                ? VideoCapability(codec: "hevc", maxWidth: longSide, maxHeight: longSide,
                                  maxFrameRate: max(60, displayMaxFrameRate))
                : nil)
        // Like a monitor's EDID: the panel's gamut and true size, so the Mac
        // makes the display P3 and reports its real dimensions. Set before
        // setPanel, whose re-hello carries them.
        receiver.displayGamut = UIScreen.main.traitCollection.displayGamut == .P3 ? "p3" : "srgb"
        receiver.panelMillimeters = Self.pixelsPerInch.map {
            CGSize(width: Double(w) / $0 * 25.4, height: Double(h) / $0 * 25.4)
        }
        receiver.setPanel(pixelsWide: w, pixelsHigh: h, scale: scale,
                          displayMaxFrameRate: displayMaxFrameRate,
                          limitsChanged: limitsChanged)
    }

    /// Panel density, known for iPads: 326 ppi for iPad mini, 264 for every
    /// other iPad (Pro, Air and iPad). Nil elsewhere: the Mac then keeps its
    /// fixed size, which is what a phone-sized panel needs anyway.
    private static let pixelsPerInch: Double? = {
        guard UIDevice.current.userInterfaceIdiom == .pad else { return nil }
        let model = DecodeBudget.currentModel
        let minis = ["iPad11,1", "iPad11,2", "iPad14,1", "iPad14,2", "iPad16,1", "iPad16,2"]
        return minis.contains(model) ? 326 : 264
    }()

    func start() {
        guard !started else { return }
        started = true
        receiver.start(port: 9000)
    }

    // MARK: - Lock vs app switch vs app quit

    // A plain app switch keeps the session (and the Mac's virtual display,
    // and therefore the user's window arrangement) alive INDEFINITELY. The
    // assertion buys ~30s of live pings; after iOS suspends us the kernel
    // still accepts the Mac's redials, so the session survives untouched
    // until we return. Only a device lock (deliberate "screen off") or the
    // app being quit ends the session. Known hole: a lock that happens
    // after we're already suspended is undetectable — no code runs and the
    // kernel behaves identically — so the display stays up until the user
    // returns or the app dies.
    private var backgroundToken: UIBackgroundTaskIdentifier = .invalid

    func sceneDidBackground() {
        // Known limitation: lock detection rides the protected-data signal,
        // which only fires when a passcode is set AND "Require Passcode" is
        // Immediately (the Face ID default). Other configurations make a
        // lock indistinguishable from an app switch, so those keep the
        // session like a backgrounded app would.
        if !UIApplication.shared.isProtectedDataAvailable {
            // Backgrounded because the device locked, not an app switch.
            Log.info("backgrounded by device lock — sleeping now")
            goToSleep()
            return
        }
        Log.info("app switched away — keeping the session, rendering paused")
        beginBackgroundAssertion()
        receiver.setRenderingPaused(true)
    }

    func sceneDidActivate() {
        endBackgroundAssertion()
        receiver.setRenderingPaused(false)
        // A fold while the app was in the background: announce the screen it
        // came back on before a redialing Mac rebuilds for the old one.
        if let panelWindow { updatePanel(window: panelWindow) }
        receiver.ensureListening()
    }

    func deviceWillLock() {
        Log.info("device locking — sleeping now")
        goToSleep()
    }

    /// Unlock arrives via the protected-data notification, which also fires
    /// when the user unlocks into ANOTHER app while we sit in the background
    /// — don't re-arm the listener or unpause rendering off-screen there;
    /// the real return still comes through scenePhase.
    func deviceDidUnlock() {
        guard UIApplication.shared.applicationState == .active else {
            Log.info("unlocked while backgrounded — staying dormant")
            return
        }
        sceneDidActivate()
    }

    /// User swiped the app away (or iOS terminates us while still running):
    /// ~5s of runtime remain, plenty for the "closing" goodbye that lets the
    /// Mac end the session immediately instead of after its silence grace.
    func appWillTerminate() {
        Log.info("app terminating — closing session")
        receiver.shutDown()
    }

    private func goToSleep() {
        receiver.enterSleep { [weak self] in
            DispatchQueue.main.async { self?.endBackgroundAssertion() }
        }
    }

    private func beginBackgroundAssertion() {
        guard backgroundToken == .invalid else { return }
        backgroundToken = UIApplication.shared.beginBackgroundTask { [weak self] in
            // Suspension takes us now; the session stays up by design (the
            // kernel keeps accepting for us) — just release the assertion.
            self?.endBackgroundAssertion()
        }
    }

    private func endBackgroundAssertion() {
        guard backgroundToken != .invalid else { return }
        UIApplication.shared.endBackgroundTask(backgroundToken)
        backgroundToken = .invalid
    }
}

// MARK: - Touch sampling

extension UIEvent {
    /// Every position UIKit recorded for `touch` in this update, oldest first.
    ///
    /// The panel samples faster than UIKit delivers, so a single `touchesMoved`
    /// stands for several real positions. This batch is that whole history and
    /// its *last* entry is `touch` itself, so forward the list as it comes:
    /// sending `touch` alongside it puts the newest sample ahead of its own
    /// history and emits it twice, which reads as backtracking on fast strokes.
    /// Falls back to the touch alone when UIKit coalesced nothing.
    func samples(for touch: UITouch) -> [UITouch] {
        let batch = coalescedTouches(for: touch) ?? []
        return batch.isEmpty ? [touch] : batch
    }
}

// MARK: - Window size

/// Reports the window it sits in when attached and on every layout. It
/// fills the root view, so a rotation, a fold or a multitasking resize lays
/// it out; reports of an unchanged window cost nothing (setPanel ignores
/// them).
private struct WindowObserver: UIViewRepresentable {
    let onLayout: (UIWindow) -> Void

    func makeUIView(context: Context) -> ObserverView {
        let view = ObserverView()
        view.isUserInteractionEnabled = false
        view.onLayout = onLayout
        return view
    }

    func updateUIView(_ view: ObserverView, context: Context) {
        view.onLayout = onLayout
    }

    final class ObserverView: UIView {
        var onLayout: ((UIWindow) -> Void)?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            if let window { onLayout?(window) }
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            if let window { onLayout?(window) }
        }
    }
}

// MARK: - Video layer host view

/// UIView whose backing layer is the AVSampleBufferDisplayLayer.
/// Forwards touches as normalized video-space coordinates (touchscreen mode).
struct VideoLayerView: UIViewRepresentable {
    let displayLayer: AVSampleBufferDisplayLayer
    let receiver: StreamReceiver
    let useMetal: Bool

    func makeUIView(context: Context) -> VideoView {
        let view = VideoView()
        view.backgroundColor = .black
        view.clipsToBounds = true   // a held frame can be larger than a folded screen
        view.isMultipleTouchEnabled = true
        view.receiver = receiver
        view.installActionsButton()

        Log.info("video view: metal=\(useMetal)")
        let metal = useMetal ? MetalVideoRenderer() : nil
        receiver.setHelloFeatures(Self.helloFeatures(metal: metal != nil))
        if let renderer = metal {
            Log.info("metal renderer active")
            view.metalRenderer = renderer
            view.layer.addSublayer(renderer.metalLayer)
            // The 120 Hz panel hold, as on the video-layer path below.
            let hold = PanelRateHold.forVideoView()
            view.panelRateHold = hold
            receiver.onDecodedFrame = { [weak renderer, weak receiver, weak hold] pixelBuffer, captureMs in
                renderer?.render(pixelBuffer, captureMs: captureMs,
                                 p3: receiver?.streamIsDisplayP3 ?? false)
                hold?.noteFrame()
            }
            renderer.onPresented = { [weak receiver] presentedTime, captureMs in
                receiver?.recordPresented(presentedTime: presentedTime, captureMs: captureMs)
            }
        } else {
            receiver.onDecodedFrame = nil   // route frames back to AVSBDL
            displayLayer.frame = view.bounds
            view.layer.addSublayer(displayLayer)
            let hold = PanelRateHold.forVideoView()
            view.panelRateHold = hold
            receiver.onFrameEnqueued = { [weak hold] in hold?.noteFrame() }
        }

        view.inputEngine.normalize = { [weak view] point in view?.normalized(point) }
        view.inputEngine.onPencil = { [weak receiver] phase, x, y, pressure, azimuth, altitude, roll, tool in
            receiver?.sendPencil(phase: phase, x: x, y: y,
                                 pressure: pressure, azimuth: azimuth,
                                 altitude: altitude, rotation: roll, tool: tool)
        }
        view.inputEngine.onProximity = { [weak receiver] entering, x, y, tool in
            receiver?.sendProximity(entering: entering, x: x, y: y, tool: tool)
        }
        view.inputEngine.canSwitchTool = { [weak receiver] in receiver?.macSupportsEraser == true }
        view.inputEngine.canScroll = { [weak receiver] in
            receiver?.macSupportsTouchButtons == true && receiver?.macSupportsScrollPhase == true
        }
        view.inputEngine.onToolChanged = { [weak view] tool in view?.showPencilTool(tool) }
        view.inputEngine.onPencilModeChanged = { [weak view] scrolls in view?.showPencilMode(scrolls) }
        view.inputEngine.install(on: view)

        // Two-finger gestures are fingers only: a palm resting beside the
        // Pencil must not make a two-finger scroll, pinch or tap with it.
        let fingerTypes = [UITouch.TouchType.direct, .indirectPointer].map { $0.rawValue as NSNumber }

        let pan = UIPanGestureRecognizer(target: view, action: #selector(VideoView.didTwoFingerPan(_:)))
        pan.minimumNumberOfTouches = 2
        pan.maximumNumberOfTouches = 2
        pan.allowedTouchTypes = fingerTypes
        view.addGestureRecognizer(pan)

        // Two-finger tap = secondary click, as on a Mac trackpad.
        let twoFingerTap = UITapGestureRecognizer(target: view, action: #selector(VideoView.didTwoFingerTap(_:)))
        twoFingerTap.numberOfTouchesRequired = 2
        // Single-finger taps must not wait for this recognizer to give up.
        twoFingerTap.delaysTouchesEnded = false
        twoFingerTap.allowedTouchTypes = fingerTypes
        view.addGestureRecognizer(twoFingerTap)

        // Pinch = trackpad magnify. Not simultaneous with the two-finger pan:
        // whichever the fingers commit to first wins, as on a trackpad.
        let pinch = UIPinchGestureRecognizer(target: view, action: #selector(VideoView.didPinch(_:)))
        // A one-finger lift must not wait for the pinch to give up: held
        // back past the long-press delay, a tap would read as a hold.
        pinch.delaysTouchesEnded = false
        pinch.allowedTouchTypes = fingerTypes
        view.addGestureRecognizer(pinch)

        // Rotate = trackpad rotate. Simultaneous with the pinch (a trackpad
        // reports both from one gesture), still exclusive with the pan.
        let rotation = UIRotationGestureRecognizer(target: view, action: #selector(VideoView.didRotate(_:)))
        rotation.delaysTouchesEnded = false
        rotation.allowedTouchTypes = fingerTypes
        rotation.delegate = view.pinchRotateDelegate
        pinch.delegate = view.pinchRotateDelegate
        view.addGestureRecognizer(rotation)

        // Local cursor echo: position updates ride the ~2ms control path
        // instead of the ~30ms video path, so the pointer feels native.
        receiver.onCursor = { [weak view] x, y, visible in
            view?.moveCursor(x: x, y: y, visible: visible)
        }
        receiver.onCursorImage = { [weak view] image, anchor, normSize in
            view?.setCursorSprite(image, anchor: anchor, normSize: normSize)
        }
        // Replay the sprite/position that arrived before this view existed
        // (first frames land after the connect-time sprite) or that the
        // previous view held (metal-renderer toggle rebuilds the view tree).
        if let sprite = receiver.cursorSprite {
            view.setCursorSprite(sprite.image, anchor: sprite.anchor, normSize: sprite.normSize)
        }
        let state = receiver.cursorState
        view.moveCursor(x: state.x, y: state.y, visible: state.visible)
        return view
    }

    func updateUIView(_ uiView: VideoView, context: Context) {
        // videoSize arrives after the format description — re-fit the layers.
        uiView.setNeedsLayout()
    }

    /// What the hello asks for: touch regions always; a P3 stream when the
    /// Metal renderer draws (into a Display P3 layer) on a P3 panel. The video
    /// layer path treats untagged video as sRGB, so it gets the sRGB stream.
    static func helloFeatures(metal: Bool) -> [String] {
        var features = [ReceiverFeature.touchRegions]
        if metal, MetalVideoRenderer.presentsDisplayP3,
           UIScreen.main.traitCollection.displayGamut == .P3 {
            features.append(ReceiverFeature.p3Video)
        }
        return features
    }

    final class VideoView: UIView {
        weak var receiver: StreamReceiver?
        var metalRenderer: MetalVideoRenderer?
        /// AVSampleBufferDisplayLayer path only: keeps a ProMotion panel at
        /// 120 Hz while this view shows a moving picture.
        var panelRateHold: PanelRateHold?
        let inputEngine = InputCaptureEngine()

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

        private var lastLoggedLayout = ""

        /// The video layer: the Metal layer or the AVSBDL, found by type —
        /// subviews (the actions button) add sublayers of their own.
        private var videoLayer: CALayer? {
            metalRenderer?.metalLayer ?? layer.sublayers?.first { $0 is AVSampleBufferDisplayLayer }
        }

        // Between a resize (rotation, fold, Split View) and the first frame of
        // the desktop the Mac rebuilds for it, the last frame is scaled to
        // cover the new shape and blurred; once the new desktop arrives it
        // swaps in under the blur, which then clears to reveal it.
        private var lastVideoSize = CGSize.zero
        private var settledBounds = CGRect.zero   // the bounds the current video was sized for
        private var holdingStaleFrame = false
        private var holdRelease: DispatchWorkItem?
        private var holdArmedFor = CGRect.zero   // the bounds the fallback reveal was armed for
        private let blurView: UIVisualEffectView = {
            let view = UIVisualEffectView(effect: nil)
            view.isUserInteractionEnabled = false
            view.layer.zPosition = 20   // above the video and the cursor
            return view
        }()

        /// Returns whether a hold just began, so the caller animates into it.
        private func updateHold() -> Bool {
            let video = receiver?.videoSize ?? .zero
            if video != lastVideoSize || video == .zero || settledBounds == .zero
                || bounds == settledBounds {
                lastVideoSize = video
                settledBounds = bounds
                releaseHold()
                return false
            }
            let began = !holdingStaleFrame
            holdingStaleFrame = true
            // A Mac that never sends a new desktop (an older sender, mirror
            // mode, a fixed Display size, or the size settled back on one it
            // already streams) must not leave the picture blurred: reveal
            // what there is. Armed per window shape, not per layout pass:
            // every receiver publish relayouts, and re-arming there would
            // push the reveal out forever.
            if began || bounds != holdArmedFor {
                holdArmedFor = bounds
                holdRelease?.cancel()
                let release = DispatchWorkItem { [weak self] in
                    guard let self else { return }
                    self.settledBounds = self.bounds
                    self.releaseHold()
                    self.setNeedsLayout()
                }
                holdRelease = release
                DispatchQueue.main.asyncAfter(deadline: .now() + 2, execute: release)
            }
            if began {
                UIView.animate(withDuration: 0.25, delay: 0, options: [.beginFromCurrentState]) {
                    self.blurView.effect = UIBlurEffect(style: .dark)
                }
            }
            return began
        }

        private func releaseHold() {
            holdRelease?.cancel()
            holdRelease = nil
            guard holdingStaleFrame else { return }
            holdingStaleFrame = false
            // A beat for the first new frame to decode under the blur.
            UIView.animate(withDuration: 0.4, delay: 0.08,
                           options: [.beginFromCurrentState, .curveEaseOut]) {
                self.blurView.effect = nil
            }
        }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            updatePanelRate()
        }

        /// The screen under a living window can change without a window
        /// change (an iPhone Duo's fold, an external display), and that
        /// relayouts, so layoutSubviews reports it too.
        private func updatePanelRate() {
            panelRateHold?.panelRate = window?.windowScene?.screen.maximumFramesPerSecond ?? 0
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            updatePanelRate()
            let holdBegan = updateHold()
            if blurView.superview == nil { addSubview(blurView) }
            blurView.frame = bounds
            positionToolBadge()
            CATransaction.begin()
            if holdBegan {
                CATransaction.setAnimationDuration(0.25)
                CATransaction.setAnimationTimingFunction(CAMediaTimingFunction(name: .easeOut))
            } else {
                CATransaction.setDisableActions(true)
            }
            // Both renderers draw into the video rect; the metal layer scales
            // its drawable to fill its frame, AVSBDL aspect-fits.
            if let renderer = metalRenderer {
                renderer.metalLayer.frame = videoRect() ?? bounds
            } else {
                videoLayer?.frame = videoRect() ?? bounds
            }
            CATransaction.commit()
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            if cursorLayer.superlayer == nil { layer.addSublayer(cursorLayer) }
            updateCursorLayout()
            CATransaction.commit()
            layoutActionsButton()
            // Rotation diagnostics — one line per layout change.
            let video = receiver?.videoSize ?? .zero
            let line = "layout: bounds=\(Int(bounds.width))x\(Int(bounds.height))"
                + " video=\(Int(video.width))x\(Int(video.height))"
                + " layer=\(Int(videoLayer?.frame.width ?? -1))x\(Int(videoLayer?.frame.height ?? -1))"
            if line != lastLoggedLayout {
                lastLoggedLayout = line
                Log.info(line)
            }
        }

        /// Aspect-fit rect of the video inside the view (inverse of normalized()),
        /// or, while a stale frame is held, the rect that covers the view.
        private func videoRect() -> CGRect? {
            guard let video = receiver?.videoSize, video != .zero,
                  bounds.width > 0, bounds.height > 0 else { return nil }
            let fit = min(bounds.width / video.width, bounds.height / video.height)
            let cover = max(bounds.width / video.width, bounds.height / video.height)
            let scale = holdingStaleFrame ? cover : fit
            let size = CGSize(width: video.width * scale, height: video.height * scale)
            return CGRect(x: (bounds.width - size.width) / 2,
                          y: (bounds.height - size.height) / 2,
                          width: size.width, height: size.height)
        }

        func moveCursor(x: Double, y: Double, visible: Bool) {
            cursorNorm = CGPoint(x: x, y: y)
            cursorVisible = visible
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            cursorLayer.isHidden = !visible || cursorLayer.contents == nil
            updateCursorLayout()
            CATransaction.commit()
        }

        func setCursorSprite(_ image: CGImage, anchor: CGPoint, normSize: CGSize) {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            cursorLayer.contents = image
            cursorLayer.anchorPoint = anchor
            cursorNormSize = normSize
            cursorLayer.isHidden = !cursorVisible
            updateCursorLayout()
            CATransaction.commit()
        }

        private func updateCursorLayout() {
            guard let rect = videoRect(), cursorNormSize != .zero else { return }
            cursorLayer.bounds = CGRect(x: 0, y: 0,
                                        width: cursorNormSize.width * rect.width,
                                        height: cursorNormSize.height * rect.height)
            cursorLayer.position = CGPoint(x: rect.minX + cursorNorm.x * rect.width,
                                           y: rect.minY + cursorNorm.y * rect.height)
        }

        // The video is aspect-fit inside the view; map view coords into the
        // displayed video rect and normalize to [0,1].
        fileprivate func normalized(_ point: CGPoint) -> (x: Double, y: Double)? {
            guard let rect = videoRect() else { return nil }
            let x = (point.x - rect.minX) / rect.width
            let y = (point.y - rect.minY) / rect.height
            return (min(max(x, 0), 1), min(max(y, 0), 1))
        }

        private func isFinger(_ touch: UITouch) -> Bool {
            switch touch.type {
            case .direct, .indirectPointer: return true
            default: return false
            }
        }

        private func isPencil(_ touch: UITouch) -> Bool {
            touch.type == .pencil
        }

        private var twoFingerActive = false
        private var lastPan = CGPoint.zero
        private var lastNorm: (x: Double, y: Double) = (0.5, 0.5)

        /// This gesture's scroll carries phases (the Mac announced `scrollPhase`).
        private var scrollPhased = false
        private var scrollStarted = false

        @objc func didTwoFingerPan(_ recognizer: UIPanGestureRecognizer) {
            guard let video = receiver?.videoSize, video != .zero else { return }
            let scale = (videoRect()?.width ?? bounds.width) / video.width
            switch recognizer.state {
            case .began:
                stopMomentum()
                twoFingerActive = true
                // Start from where recognition happened: the slop the fingers
                // travelled before it would otherwise land as one jump.
                lastPan = recognizer.translation(in: self)
                scrollPhased = receiver?.macSupportsScrollPhase ?? false
                scrollStarted = false
                // macOS delivers scroll to whatever sits under the cursor, and
                // the cursor no longer follows the fingers now that a press is
                // withheld until it commits. Put it on the gesture once, up
                // front, so the scroll lands on the window being touched. Once
                // only: a real trackpad does not drag the cursor while
                // scrolling, and moving it mid-gesture would change the target.
                if let n = normalized(recognizer.location(in: self)) {
                    lastNorm = n
                    receiver?.sendTouch(phase: "moved", x: n.x, y: n.y)
                }
            case .changed:
                let t = recognizer.translation(in: self)
                // Deltas in video pixels, natural-scrolling direction.
                let dx = (t.x - lastPan.x) / scale, dy = (t.y - lastPan.y) / scale
                lastPan = t
                if scrollPhased {
                    receiver?.sendScroll(dx: dx, dy: dy, phase: scrollStarted ? "changed" : "began")
                    scrollStarted = true
                } else {
                    receiver?.sendScroll(dx: dx, dy: dy)
                }
            default:
                twoFingerActive = false
                guard scrollPhased, scrollStarted else { return }
                scrollStarted = false
                receiver?.sendScroll(dx: 0, dy: 0, phase: "ended")
                if recognizer.state == .ended {
                    startMomentum(velocity: recognizer.velocity(in: self), videoScale: scale)
                }
            }
        }

        // MARK: Scroll momentum
        //
        // A flick keeps the content coasting after the fingers lift, like a Mac
        // trackpad. Generated here rather than on the Mac: the phone has the
        // real finger velocity, the Mac only deltas after network jitter.
        // Constants from Sill (#372): 0.96 decay per 1/60 s gives a 1–2 s
        // coast, within a trackpad's 1.5–2.5 s.

        private var momentumLink: CADisplayLink?
        /// View points per second, natural-scrolling sign.
        private var momentumVelocity = CGPoint.zero
        private var momentumVideoScale: CGFloat = 1
        private var momentumStarted = false
        private var momentumLastTimestamp: CFTimeInterval = 0
        /// Slower lift-offs are a deliberate stop, not a flick.
        private let momentumMinimumSpeed: CGFloat = 150
        private let momentumDecayPerFrame: CGFloat = 0.96
        /// Coasting stops once a 60 Hz frame would move less than this (points).
        private let momentumStopDelta: CGFloat = 0.3

        private func startMomentum(velocity: CGPoint, videoScale: CGFloat) {
            stopMomentum()
            guard hypot(velocity.x, velocity.y) >= momentumMinimumSpeed else { return }
            momentumVelocity = velocity
            momentumVideoScale = videoScale
            momentumStarted = false
            momentumLastTimestamp = 0
            let link = CADisplayLink(target: MomentumTarget(self), selector: #selector(MomentumTarget.tick(_:)))
            // 60 Hz on ProMotion too, so the Mac's message rate does not double.
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 60, preferred: 60)
            link.add(to: .main, forMode: .common)
            momentumLink = link
        }

        fileprivate func momentumTick(_ link: CADisplayLink) {
            let dt = momentumLastTimestamp == 0 ? 1.0 / 60 : link.timestamp - momentumLastTimestamp
            momentumLastTimestamp = link.timestamp
            let frames = CGFloat(dt * 60)
            let decay = pow(momentumDecayPerFrame, frames)
            momentumVelocity = CGPoint(x: momentumVelocity.x * decay, y: momentumVelocity.y * decay)
            let dx = momentumVelocity.x * CGFloat(dt), dy = momentumVelocity.y * CGFloat(dt)
            guard hypot(dx, dy) >= momentumStopDelta * frames else {
                stopMomentum()
                return
            }
            receiver?.sendScroll(dx: dx / momentumVideoScale, dy: dy / momentumVideoScale,
                                 phase: momentumStarted ? "momentumChanged" : "momentumBegan")
            momentumStarted = true
        }

        /// Stop coasting, e.g. because a finger landed: a touch on a trackpad
        /// catches the content too.
        private func stopMomentum() {
            momentumLink?.invalidate()
            momentumLink = nil
            if momentumStarted {
                momentumStarted = false
                receiver?.sendScroll(dx: 0, dy: 0, phase: "momentumEnded")
            }
        }

        override func willMove(toWindow newWindow: UIWindow?) {
            super.willMove(toWindow: newWindow)
            if newWindow == nil { stopMomentum() }
        }

        // MARK: Mac actions button
        //
        // An AssistiveTouch-style floating button: tap for a menu of the Mac's
        // system actions (`welcome.actions`), drag it to either edge. Shown
        // only when the Mac offers actions and the user has not turned it off.

        static let actionsButtonKey = "actionsButton"
        /// Settings: one finger scrolls (touchscreen rules, the default) or
        /// moves and drags the pointer like a mouse.
        static let oneFingerScrollKey = "oneFingerScroll"
        private static let actionsButtonRightKey = "actionsButtonRight"
        private static let actionsButtonYKey = "actionsButtonY"
        private static let actionItems: [(name: String, title: String, symbol: String)] = [
            ("missionControl", "Mission Control", "rectangle.3.group"),
            ("appExpose", "App Exposé", "macwindow.on.rectangle"),
            ("showDesktop", "Show Desktop", "menubar.dock.rectangle"),
            ("apps", "Apps", "square.grid.3x3"),
            ("spotlight", "Spotlight", "magnifyingglass"),
            ("spaceLeft", "Previous Space", "arrow.left.square"),
            ("spaceRight", "Next Space", "arrow.right.square"),
        ]
        private let actionsButtonSize: CGFloat = 52
        private let actionsButtonIdleAlpha: CGFloat = 0.7
        private var actionsButton: UIButton?
        private var draggingActionsButton = false
        private var actionsSubscriptions = Set<AnyCancellable>()

        func installActionsButton() {
            guard let receiver, actionsButton == nil else { return }
            var config = UIButton.Configuration.filled()
            config.image = UIImage(systemName: "circle.grid.2x2.fill")
            config.cornerStyle = .capsule
            config.baseBackgroundColor = UIColor.black.withAlphaComponent(0.55)
            config.baseForegroundColor = .white
            let button = RoundButton(configuration: config)
            button.bounds = CGRect(x: 0, y: 0, width: actionsButtonSize, height: actionsButtonSize)
            button.alpha = actionsButtonIdleAlpha
            button.layer.zPosition = 30   // above the cursor and the resize blur
            button.showsMenuAsPrimaryAction = true
            if #available(iOS 16.0, *) { button.preferredMenuElementOrder = .fixed }
            button.accessibilityLabel = "Mac actions"
            button.isHidden = true
            button.addGestureRecognizer(UIPanGestureRecognizer(target: self, action: #selector(dragActionsButton(_:))))
            addSubview(button)
            actionsButton = button

            receiver.$macActions
                .receive(on: DispatchQueue.main)
                .sink { [weak self] in self?.updateActionsButton($0) }
                .store(in: &actionsSubscriptions)
            // The settings toggle writes this one default; watch only it.
            UserDefaults.standard.publisher(for: \.actionsButton)
                .dropFirst()
                .receive(on: DispatchQueue.main)
                .sink { [weak self] _ in self?.updateActionsButton(self?.receiver?.macActions ?? []) }
                .store(in: &actionsSubscriptions)
        }

        private func updateActionsButton(_ actions: [String]) {
            guard let button = actionsButton else { return }
            let enabled = UserDefaults.standard.actionsButton
            let items = Self.actionItems.filter { actions.contains($0.name) }.map { item in
                UIAction(title: item.title, image: UIImage(systemName: item.symbol)) { [weak self] _ in
                    self?.receiver?.sendGesture(action: item.name)
                }
            }
            button.menu = UIMenu(children: items)
            button.isHidden = !enabled || items.isEmpty
            setNeedsLayout()
        }

        /// The usable area for the button: inside the safe area, off the edge.
        private func actionsButtonArea() -> CGRect {
            bounds.inset(by: safeAreaInsets).insetBy(dx: 8, dy: 8)
        }

        private func layoutActionsButton() {
            guard let button = actionsButton, !button.isHidden, !draggingActionsButton else { return }
            let area = actionsButtonArea()
            guard area.width > actionsButtonSize, area.height > actionsButtonSize else { return }
            let defaults = UserDefaults.standard
            let right = defaults.object(forKey: Self.actionsButtonRightKey) as? Bool ?? true
            let fraction = defaults.object(forKey: Self.actionsButtonYKey) as? Double ?? 0.75
            let half = actionsButtonSize / 2
            button.center = CGPoint(x: right ? area.maxX - half : area.minX + half,
                                    y: area.minY + half + CGFloat(fraction) * (area.height - actionsButtonSize))
        }

        /// Drag anywhere; on release it snaps to the nearer side edge and
        /// remembers the side and height, so it survives rotation.
        @objc private func dragActionsButton(_ recognizer: UIPanGestureRecognizer) {
            guard let button = actionsButton else { return }
            switch recognizer.state {
            case .began:
                draggingActionsButton = true
                button.alpha = 1
            case .changed:
                let t = recognizer.translation(in: self)
                button.center = CGPoint(x: button.center.x + t.x, y: button.center.y + t.y)
                recognizer.setTranslation(.zero, in: self)
            default:
                draggingActionsButton = false
                let area = actionsButtonArea()
                let travel = max(area.height - actionsButtonSize, 1)
                let fraction = (button.center.y - area.minY - actionsButtonSize / 2) / travel
                UserDefaults.standard.set(button.center.x > bounds.midX, forKey: Self.actionsButtonRightKey)
                UserDefaults.standard.set(Double(min(max(fraction, 0), 1)), forKey: Self.actionsButtonYKey)
                UIView.animate(withDuration: 0.3, delay: 0, usingSpringWithDamping: 0.8,
                               initialSpringVelocity: 0) {
                    self.layoutActionsButton()
                    button.alpha = self.actionsButtonIdleAlpha
                }
            }
        }

        private var lastPinchScale: CGFloat = 1

        /// A Mac without `magnify` would drop the pinch, so don't let it take
        /// two fingers away from scrolling there.
        override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            // A passthrough gesture is the page's to interpret: no local
            // two-finger scroll, pinch, rotate or tap on top of it.
            if !passthroughIDs.isEmpty,
               recognizer is UIPanGestureRecognizer || recognizer is UIPinchGestureRecognizer
                || recognizer is UIRotationGestureRecognizer || recognizer is UITapGestureRecognizer {
                return false
            }
            if recognizer is UIPinchGestureRecognizer, receiver?.macSupportsMagnify != true { return false }
            if recognizer is UIRotationGestureRecognizer, receiver?.macSupportsRotate != true { return false }
            return super.gestureRecognizerShouldBegin(recognizer)
        }

        /// Lets pinch and rotation run together, and nothing else.
        final class PinchRotateDelegate: NSObject, UIGestureRecognizerDelegate {
            func gestureRecognizer(_ a: UIGestureRecognizer,
                                   shouldRecognizeSimultaneouslyWith b: UIGestureRecognizer) -> Bool {
                let pair: (UIGestureRecognizer) -> Bool = {
                    $0 is UIPinchGestureRecognizer || $0 is UIRotationGestureRecognizer
                }
                return pair(a) && pair(b)
            }
        }
        let pinchRotateDelegate = PinchRotateDelegate()

        /// Rotation below this is the wobble of a pinch, not a turn: a
        /// trackpad ignores it too, so a zoom doesn't also tilt the image.
        private let rotateDeadZone: CGFloat = .pi / 18   // 10°
        private var lastRotation: CGFloat = 0
        private var rotateStarted = false

        /// UIKit rotation is radians, clockwise positive; the Mac wants
        /// degrees, counterclockwise positive (NSEvent.rotation).
        private static func macDegrees(_ radians: CGFloat) -> Double { -Double(radians) * 180 / .pi }

        @objc func didRotate(_ recognizer: UIRotationGestureRecognizer) {
            switch recognizer.state {
            case .began, .changed:
                if !rotateStarted {
                    guard abs(recognizer.rotation) >= rotateDeadZone else { return }
                    stopMomentum()
                    if let n = normalized(recognizer.location(in: self)) {
                        lastNorm = n
                        receiver?.sendTouch(phase: "moved", x: n.x, y: n.y)
                    }
                    rotateStarted = true
                    lastRotation = recognizer.rotation
                    receiver?.sendRotate(phase: "began", rotation: Self.macDegrees(recognizer.rotation))
                    return
                }
                let delta = recognizer.rotation - lastRotation
                lastRotation = recognizer.rotation
                receiver?.sendRotate(phase: "changed", rotation: Self.macDegrees(delta))
            case .ended:
                if rotateStarted { receiver?.sendRotate(phase: "ended", rotation: 0) }
                rotateStarted = false
            default:
                if rotateStarted { receiver?.sendRotate(phase: "cancelled", rotation: 0) }
                rotateStarted = false
            }
        }

        // MARK: Pencil tool badge

        private lazy var toolBadge: UILabel = {
            let label = PaddedLabel()
            label.text = "Eraser"
            label.font = .systemFont(ofSize: 13, weight: .semibold)
            label.textAlignment = .center
            label.textColor = .white
            label.backgroundColor = UIColor.systemPink.withAlphaComponent(0.85)
            label.layer.cornerRadius = 11
            label.layer.masksToBounds = true
            label.isHidden = true
            label.isUserInteractionEnabled = false
            label.layer.zPosition = 20
            addSubview(label)
            return label
        }()

        private final class PaddedLabel: UILabel {
            override var intrinsicContentSize: CGSize {
                let s = super.intrinsicContentSize
                return CGSize(width: s.width + 20, height: s.height + 8)
            }
        }

        /// Shown while Apple Pencil is the eraser, so the Mac's state is never a surprise.
        func showPencilTool(_ tool: PencilTool) {
            toolBadge.isHidden = tool != .eraser
            positionToolBadge()
        }

        private func positionToolBadge() {
            guard !toolBadge.isHidden else { return }
            toolBadge.sizeToFit()
            let size = toolBadge.intrinsicContentSize
            toolBadge.frame = CGRect(x: bounds.midX - size.width / 2,
                                     y: safeAreaInsets.top + 8,
                                     width: size.width, height: size.height)
        }

        private lazy var modeToast: UILabel = {
            let label = PaddedLabel()
            label.font = .systemFont(ofSize: 13, weight: .semibold)
            label.textAlignment = .center
            label.textColor = .white
            label.backgroundColor = UIColor.black.withAlphaComponent(0.7)
            label.layer.cornerRadius = 11
            label.layer.masksToBounds = true
            label.alpha = 0
            label.isUserInteractionEnabled = false
            label.layer.zPosition = 20
            addSubview(label)
            return label
        }()
        private var modeToastHide: DispatchWorkItem?

        /// Squeeze switched the Pencil's mode: say which, briefly, below the
        /// eraser label's spot.
        func showPencilMode(_ scrolls: Bool) {
            modeToast.text = scrolls ? "Pencil: Scroll" : "Pencil: Draw"
            let size = modeToast.intrinsicContentSize
            modeToast.frame = CGRect(x: bounds.midX - size.width / 2,
                                     y: safeAreaInsets.top + 40,
                                     width: size.width, height: size.height)
            modeToast.alpha = 1
            modeToastHide?.cancel()
            let hide = DispatchWorkItem { [weak self] in
                UIView.animate(withDuration: 0.3) { self?.modeToast.alpha = 0 }
            }
            modeToastHide = hide
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.5, execute: hide)
        }

        @objc func didPinch(_ recognizer: UIPinchGestureRecognizer) {
            switch recognizer.state {
            case .began:
                stopMomentum()
                // The Mac magnifies the window under the pointer: put it on the pinch.
                if let n = normalized(recognizer.location(in: self)) {
                    lastNorm = n
                    receiver?.sendTouch(phase: "moved", x: n.x, y: n.y)
                }
                lastPinchScale = 1
                fallthrough
            case .changed:
                // Relative change, so the Mac's running product equals the pinch.
                let m = recognizer.scale / lastPinchScale - 1
                lastPinchScale = recognizer.scale
                receiver?.sendMagnify(phase: recognizer.state == .began ? "began" : "changed",
                                      magnification: m)
            case .ended:
                receiver?.sendMagnify(phase: "ended", magnification: 0)
            default:
                receiver?.sendMagnify(phase: "cancelled", magnification: 0)
            }
        }

        @objc func didTwoFingerTap(_ recognizer: UITapGestureRecognizer) {
            guard recognizer.state == .ended, receiver?.macSupportsTouchButtons == true,
                  let n = normalized(recognizer.location(in: self)) else { return }
            lastNorm = n
            press(at: n, button: "right")
            receiver?.sendTouch(phase: "ended", x: n.x, y: n.y, button: "right")
        }

        // A press is only a click once we know a second finger is not coming.
        // Sending `began` on contact posted a mouse-down we then had to take
        // back, and taking it back only works when UIKit happens to deliver
        // `cancelled`; when the pan recognizer misses and we get a plain
        // `ended` instead, that down/up pair *is* a click, which is why every
        // other two-finger scroll opened whatever sat under the first finger.
        // So hold the down until the gesture commits to being one.
        private var pendingDown: (x: Double, y: Double)?
        private var downSent = false
        private var holdTimer: DispatchWorkItem?

        /// Movement (in points) that turns a held press into a drag.
        private let dragSlop: CGFloat = 10
        /// A press this long with no second finger is a deliberate hold, so
        /// commit it: press-and-hold menus and drag handles need the button.
        /// Only for Macs without the touchscreen rules (see `touchScrolls`),
        /// which get `longPressDelay` instead.
        private let holdDelay: TimeInterval = 0.12
        /// A press held this long without moving is a secondary click, the way
        /// macOS 27 Sidecar and UIKit's long press read it. Moving first is a drag.
        private let longPressDelay: TimeInterval = 0.5
        private var pendingDownPoint: CGPoint = .zero
        private let secondaryClickFeedback = UIImpactFeedbackGenerator(style: .medium)

        /// Emit the withheld `began`, at the point the finger first landed so a
        /// drag starts where the user touched rather than where slop was crossed.
        private func commitPendingDown() {
            guard let p = pendingDown, !downSent else { return }
            downSent = true
            holdTimer?.cancel()
            holdTimer = nil
            press(at: p)
        }

        /// Move the pointer to the press, then press. Some apps act on the
        /// position the last mouse move left (#310), so the button must not
        /// arrive with the jump.
        private func press(at p: (x: Double, y: Double), button: String? = nil) {
            receiver?.sendTouch(phase: "moved", x: p.x, y: p.y)
            receiver?.sendTouch(phase: "began", x: p.x, y: p.y, button: button)
        }

        /// Drop the press without a trace. Nothing reached the Mac, so there is
        /// no button to release and no click to suppress.
        private func discardPendingDown() {
            pendingDown = nil
            downSent = false
            holdTimer?.cancel()
            holdTimer = nil
            intent = .deciding
        }

        // MARK: One finger, touchscreen style
        //
        // With a Mac that takes `touch.button` and `scroll.phase`, one finger
        // behaves as on the iPhone itself and as in macOS 27 Sidecar: dragging
        // scrolls; to select or drag something, hold still for
        // `longPressDelay` (a tap of haptics confirms), then move; holding and
        // lifting without moving is a secondary click; a tap is a click.

        private enum FingerIntent { case deciding, scrolling, held, pressing }
        private var intent = FingerIntent.deciding
        /// Fixed per press: the touchscreen-style rules apply to this one.
        private var touchScrolls = false
        private var fingerScrollStarted = false
        private var lastFingerPoint = CGPoint.zero
        /// Recent (timestamp, location) samples for the lift-off velocity.
        private var fingerSamples: [(t: TimeInterval, p: CGPoint)] = []
        /// When the finger landed (UITouch clock), to judge a hold by when the
        /// finger actually lifted rather than when UIKit delivered the lift.
        private var fingerDownTime: TimeInterval = 0

        private func videoScale() -> CGFloat? {
            guard let video = receiver?.videoSize, video != .zero else { return nil }
            return (videoRect()?.width ?? bounds.width) / video.width
        }

        /// The finger stayed put for `longPressDelay`: from now on moving drags
        /// with the button down, lifting is a secondary click.
        private func armHold() {
            guard intent == .deciding, pendingDown != nil else { return }
            intent = .held
            holdTimer = nil
            secondaryClickFeedback.impactOccurred()
        }

        private func beginFingerScroll(at location: CGPoint, time: TimeInterval) {
            intent = .scrolling
            holdTimer?.cancel()
            holdTimer = nil
            // The Mac scrolls whatever is under the pointer: put it where the
            // finger landed, once, as the two-finger pan does.
            if let p = pendingDown { receiver?.sendTouch(phase: "moved", x: p.x, y: p.y) }
            pendingDown = nil
            fingerScrollStarted = false
            // Start from here, not from the landing point, so the slop is not
            // one jump.
            lastFingerPoint = location
            fingerSamples = [(time, location)]
        }

        private func continueFingerScroll(_ touch: UITouch, _ event: UIEvent?) {
            guard let scale = videoScale() else { return }
            var dx: CGFloat = 0, dy: CGFloat = 0
            for t in event?.samples(for: touch) ?? [touch] {
                let p = t.location(in: self)
                dx += p.x - lastFingerPoint.x
                dy += p.y - lastFingerPoint.y
                lastFingerPoint = p
                fingerSamples.append((t.timestamp, p))
            }
            if let last = fingerSamples.last?.t {
                fingerSamples.removeAll { last - $0.t > 0.1 }
            }
            guard dx != 0 || dy != 0 else { return }
            // Natural direction: content follows the finger.
            receiver?.sendScroll(dx: dx / scale, dy: dy / scale,
                                 phase: fingerScrollStarted ? "changed" : "began")
            fingerScrollStarted = true
        }

        private func endFingerScroll(liftedAt time: TimeInterval?) {
            if fingerScrollStarted {
                receiver?.sendScroll(dx: 0, dy: 0, phase: "ended")
                // Velocity over the last ~0.1 s; a finger that stopped before
                // lifting has none (it set the content down, no flick).
                if let time, let scale = videoScale(),
                   let first = fingerSamples.first, let last = fingerSamples.last,
                   last.t - first.t > 0.008, time - last.t < 0.05 {
                    let dt = CGFloat(last.t - first.t)
                    startMomentum(velocity: CGPoint(x: (last.p.x - first.p.x) / dt,
                                                    y: (last.p.y - first.p.y) / dt),
                                  videoScale: scale)
                }
            }
            fingerScrollStarted = false
            fingerSamples = []
            intent = .deciding
        }

        private func sendTouchscreen(_ phase: String, _ touch: UITouch, _ norm: (x: Double, y: Double), _ event: UIEvent?) {
            let location = touch.location(in: self)
            switch phase {
            case "began":
                pendingDown = norm
                pendingDownPoint = location
                fingerDownTime = touch.timestamp
                downSent = false
                intent = .deciding
                secondaryClickFeedback.prepare()
                let work = DispatchWorkItem { [weak self] in self?.armHold() }
                holdTimer = work
                DispatchQueue.main.asyncAfter(deadline: .now() + longPressDelay, execute: work)
            case "moved":
                let moved = hypot(location.x - pendingDownPoint.x, location.y - pendingDownPoint.y)
                switch intent {
                case .deciding:
                    if moved > dragSlop { beginFingerScroll(at: location, time: touch.timestamp) }
                case .scrolling:
                    continueFingerScroll(touch, event)
                case .held:
                    guard moved > dragSlop else { return }
                    intent = .pressing
                    commitPendingDown()
                    forwardMoves(touch, event)
                case .pressing:
                    forwardMoves(touch, event)
                }
            case "ended":
                // A lift delivered late (a gesture recognizer held it back)
                // after a short press is still a tap, not a hold.
                if intent == .held, touch.timestamp - fingerDownTime < longPressDelay {
                    intent = .deciding
                }
                switch intent {
                case .deciding:
                    // A tap: nothing was posted yet, so post the whole click now.
                    commitPendingDown()
                    if downSent { receiver?.sendTouch(phase: "ended", x: norm.x, y: norm.y) }
                case .held:
                    if let p = pendingDown {
                        press(at: p, button: "right")
                        receiver?.sendTouch(phase: "ended", x: p.x, y: p.y, button: "right")
                    }
                case .scrolling:
                    endFingerScroll(liftedAt: touch.timestamp)
                case .pressing:
                    receiver?.sendTouch(phase: "ended", x: norm.x, y: norm.y)
                }
                discardPendingDown()
            default:   // cancelled
                if intent == .scrolling { endFingerScroll(liftedAt: nil) }
                if downSent { receiver?.sendTouch(phase: "cancelled", x: norm.x, y: norm.y) }
                discardPendingDown()
            }
        }

        /// Forward every coalesced sample so the Mac gets the full-rate drag,
        /// then UIKit's predicted touch so the cursor leads toward where the
        /// finger will be (~1 frame of perceived latency back; corrected by the
        /// next real sample).
        private func forwardMoves(_ touch: UITouch, _ event: UIEvent?) {
            for t in event?.samples(for: touch) ?? [touch] {
                if let n = normalized(t.location(in: self)) {
                    lastNorm = n
                    receiver?.sendTouch(phase: "moved", x: n.x, y: n.y)
                }
            }
            if let predicted = event?.predictedTouches(for: touch)?.last,
               let n = normalized(predicted.location(in: self)) {
                receiver?.sendTouch(phase: "moved", x: n.x, y: n.y)
            }
        }

        private func send(_ phase: String, _ touches: Set<UITouch>, _ event: UIEvent?) {
            let fingers = touches.filter { actsAsFinger($0) }
            guard !fingers.isEmpty else { return }
            // Ignore single-finger events while a two-finger gesture runs,
            // and end the click if a second finger joins mid-press.
            if twoFingerActive || (event?.allTouches?.filter { actsAsFinger($0) }.count ?? 1) > 1 {
                if intent == .scrolling { endFingerScroll(liftedAt: nil) }
                if downSent {
                    receiver?.sendTouch(phase: "cancelled", x: lastNorm.x, y: lastNorm.y)
                }
                discardPendingDown()
                return
            }
            guard let touch = fingers.first,
                  let norm = normalized(touch.location(in: self)) else { return }
            lastNorm = norm

            if phase == "began" {
                // A Pencil in Scroll mode always gets the touchscreen rules;
                // the finger setting is for fingers.
                touchScrolls = (receiver?.macSupportsTouchButtons ?? false)
                    && (receiver?.macSupportsScrollPhase ?? false)
                    && (isPencil(touch)
                        || UserDefaults.standard.object(forKey: Self.oneFingerScrollKey) as? Bool ?? true)
            }
            if touchScrolls {
                sendTouchscreen(phase, touch, norm, event)
                return
            }

            switch phase {
            case "began":
                let location = touch.location(in: self)
                pendingDown = norm
                pendingDownPoint = location
                downSent = false
                let work = DispatchWorkItem { [weak self] in self?.commitPendingDown() }
                holdTimer = work
                DispatchQueue.main.asyncAfter(deadline: .now() + holdDelay, execute: work)
                return
            case "ended":
                // A tap: nothing was posted yet, so post the whole click now.
                if pendingDown != nil, !downSent { commitPendingDown() }
                // No down means the press was already discarded (a second
                // finger took it), so there is nothing to release.
                if downSent { receiver?.sendTouch(phase: "ended", x: norm.x, y: norm.y) }
                discardPendingDown()
                return
            case "cancelled":
                if downSent {
                    receiver?.sendTouch(phase: "cancelled", x: norm.x, y: norm.y)
                }
                discardPendingDown()
                return
            case "moved":
                if pendingDown != nil, !downSent {
                    let moved = hypot(touch.location(in: self).x - pendingDownPoint.x,
                                      touch.location(in: self).y - pendingDownPoint.y)
                    // Below slop the finger is still deciding: track the cursor
                    // (the Mac turns a move without a down into mouseMoved) but
                    // keep the button up so a second finger can still cancel.
                    if moved > dragSlop { commitPendingDown() }
                }
            default:
                break
            }

            if phase == "moved" {
                forwardMoves(touch, event)
                return
            }
            receiver?.sendTouch(phase: phase, x: norm.x, y: norm.y)
        }

        private func sendPencilAsTouch(_ phase: String, _ touches: Set<UITouch>, _ event: UIEvent?) {
            guard let touch = touches.first,
                  let norm = normalized(touch.location(in: self)) else { return }
            lastNorm = norm
            if phase == "moved" {
                forwardMoves(touch, event)
                return
            }
            receiver?.sendTouch(phase: phase, x: norm.x, y: norm.y)
        }

        // MARK: Touch passthrough (tools/hz120/touch-passthrough/PLAN.md)

        /// Fingers of a gesture that began over a debug-Chrome tab on the Mac,
        /// by wire id. They go raw as `touches` frames until the last one lifts,
        /// with no local rules, and the page interprets them. Decided when the
        /// first finger lands.
        private var passthroughIDs: [ObjectIdentifier: Int] = [:]
        private var passthroughPoints: [Int: (x: Double, y: Double, r: Double, f: Double)] = [:]
        private var nextPassthroughID = 1

        private static func passthroughForce(_ touch: UITouch) -> Double {
            touch.maximumPossibleForce > 0
                ? min(max(Double(touch.force / touch.maximumPossibleForce), 0), 1) : 0.5
        }

        /// Takes the fingers of a passthrough gesture and sends the frame;
        /// returns the touches it took (none when the gesture is local).
        private func routePassthrough(_ phase: String, _ touches: Set<UITouch>,
                                      _ event: UIEvent?) -> Set<UITouch> {
            let fingers = touches.filter { $0.type == .direct }
            guard !fingers.isEmpty else { return [] }
            if passthroughIDs.isEmpty {
                // Only a fresh gesture starts one: its first finger lands in a
                // region, and no finger is already down under the local rules.
                guard phase == "began", receiver?.macSupportsTouches == true,
                      (event?.allTouches?.filter { $0.type == .direct }.count ?? fingers.count) == fingers.count,
                      let first = fingers.first,
                      let n = normalized(first.location(in: self)),
                      receiver?.touchRegions.contains(x: n.x, y: n.y) == true
                else { return [] }
            }
            var taken: Set<UITouch> = []
            for touch in fingers {
                let key = ObjectIdentifier(touch)
                if phase == "began", passthroughIDs[key] == nil {
                    passthroughIDs[key] = nextPassthroughID
                    nextPassthroughID += 1
                }
                guard let id = passthroughIDs[key] else { continue }
                taken.insert(touch)
                if phase == "ended" || phase == "cancelled" {
                    passthroughIDs[key] = nil
                    passthroughPoints[id] = nil
                } else if let n = normalized(touch.location(in: self)) {
                    passthroughPoints[id] = (n.x, n.y, Double(touch.majorRadius), Self.passthroughForce(touch))
                }
            }
            guard !taken.isEmpty else { return [] }
            let points = passthroughPoints.sorted { $0.key < $1.key }.map {
                (id: $0.key, x: $0.value.x, y: $0.value.y, r: $0.value.r, f: $0.value.f)
            }
            // One finger cancelled while others stay is just that finger lifting.
            receiver?.sendTouches(phase: phase == "cancelled" && !points.isEmpty ? "ended" : phase,
                                  points: points)
            if passthroughIDs.isEmpty { nextPassthroughID = 1 }
            return taken
        }

        /// Pencil touches that landed in Scroll mode: they take the finger
        /// rules until they lift, so a squeeze mid-stroke doesn't change them.
        private var scrollingPencils: Set<ObjectIdentifier> = []

        /// A finger, or a Pencil in Scroll mode. While a Pencil scrolls, resting
        /// fingers are not fingers (palm rejection), as while it draws.
        private func actsAsFinger(_ touch: UITouch) -> Bool {
            if isPencil(touch) { return scrollingPencils.contains(ObjectIdentifier(touch)) }
            return isFinger(touch) && scrollingPencils.isEmpty
        }

        private func routeTouches(_ phase: String, _ touches: Set<UITouch>, _ event: UIEvent?, ended: Bool) {
            let touches = touches.subtracting(routePassthrough(phase, touches, event))
            guard !touches.isEmpty else { return }
            if phase == "began", inputEngine.pencilScrolls,
               receiver?.macSupportsTouchButtons == true, receiver?.macSupportsScrollPhase == true {
                for touch in touches where isPencil(touch) {
                    scrollingPencils.insert(ObjectIdentifier(touch))
                }
            }
            let scrollingPencil = touches.filter {
                isPencil($0) && scrollingPencils.contains(ObjectIdentifier($0))
            }
            if !scrollingPencil.isEmpty {
                send(phase, scrollingPencil, event)
                if ended { scrollingPencil.forEach { scrollingPencils.remove(ObjectIdentifier($0)) } }
            }
            // Resting fingers are ignored while a Pencil scrolls.
            if !scrollingPencils.isEmpty || !scrollingPencil.isEmpty {
                return
            }

            let pencil = touches.filter { isPencil($0) }
            let finger = touches.filter { isFinger($0) }
            let usePencilWire = receiver?.macSupportsPencilWire ?? false

            if !pencil.isEmpty {
                if usePencilWire {
                    inputEngine.handle(pencil, event: event, ended: ended)
                } else {
                    sendPencilAsTouch(phase, pencil, event)
                }
            }
            // Palm rejection: ignore resting fingers while the pen is down.
            if !finger.isEmpty && !inputEngine.hasActivePen {
                send(phase, finger, event)
            }
        }

        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
            stopMomentum()
            routeTouches("began", touches, event, ended: false)
        }
        override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
            routeTouches("moved", touches, event, ended: false)
        }
        override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
            routeTouches("ended", touches, event, ended: true)
        }
        override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
            routeTouches("cancelled", touches, event, ended: true)
        }
    }
}

extension UserDefaults {
    /// KVO-observable `VideoView.actionsButtonKey` (the property name must
    /// equal the key for UserDefaults to emit changes).
    @objc dynamic var actionsButton: Bool {
        object(forKey: VideoLayerView.VideoView.actionsButtonKey) as? Bool ?? true
    }
}

/// A button that only takes touches inside its circle, so the square's
/// corners don't steal taps meant for the desktop around it.
private final class RoundButton: UIButton {
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        hypot(point.x - bounds.midX, point.y - bounds.midY) <= min(bounds.width, bounds.height) / 2
    }
}

/// CADisplayLink retains its target; this keeps the link from retaining the
/// view, so a view torn down mid-coast is not kept alive by its own momentum.
private final class MomentumTarget {
    weak var view: VideoLayerView.VideoView?
    init(_ view: VideoLayerView.VideoView) { self.view = view }

    @objc func tick(_ link: CADisplayLink) {
        guard let view else { link.invalidate(); return }
        view.momentumTick(link)
    }
}

// MARK: - Apple Pencil capture

/// Captures Apple Pencil hover and stroke on a host view.
/// Finger touches stay on VideoView's existing `touch` wire path.
///
/// TODO: Capture Apple Pencil Pro barrel roll (UIKit rollAngle, iOS 17.5+) once
/// hardware is available for testing.
final class InputCaptureEngine: NSObject {
    var onPencil: ((_ phase: String, _ x: Double, _ y: Double,
                    _ pressure: Double, _ azimuth: Double, _ altitude: Double,
                    _ roll: Double, _ tool: PencilTool) -> Void)?
    var onProximity: ((_ entering: Bool, _ x: Double, _ y: Double, _ tool: PencilTool) -> Void)?
    /// Called when Apple Pencil double-tap flips the tool.
    var onToolChanged: ((PencilTool) -> Void)?
    /// Whether the connected Mac takes the eraser (`welcome.input` has "eraser").
    var canSwitchTool: () -> Bool = { false }

    /// Settings: the mode the Pencil starts in (false = Draw).
    static let pencilStartsScrollingKey = "pencilStartsScrolling"
    /// Scroll mode: the Pencil takes the finger rules (drag scrolls, tap
    /// clicks, hold then drag presses). Draw mode: it is a tablet pen.
    /// Squeeze (Apple Pencil Pro) switches.
    private(set) var pencilScrolls = UserDefaults.standard.bool(forKey: pencilStartsScrollingKey)
    /// Called when squeeze switches the mode (true = Scroll).
    var onPencilModeChanged: ((Bool) -> Void)?
    /// Whether the connected Mac has the touchscreen rules Scroll mode needs.
    var canScroll: () -> Bool = { false }

    /// True while at least one pen contact is on the glass (palm rejection).
    var hasActivePen: Bool { !activePens.isEmpty }

    /// Map a point in the host view to normalized video coordinates.
    var normalize: ((CGPoint) -> (x: Double, y: Double)?)?

    private weak var hostView: UIView?
    private var activePens: Set<UInt64> = []
    private var proximityActive = false
    /// The Pencil end in use. Double-tap or squeeze flips it, as in iPad
    /// drawing apps; the Mac sees a pen flipped over to its eraser.
    private(set) var tool = PencilTool.pen
    /// A flip asked for mid-stroke, applied at the lift.
    private var pendingFlip = false
    private var lastPoint: (x: Double, y: Double) = (0.5, 0.5)

    /// The tool on the wire: the pen unless this Mac knows the eraser.
    private var wireTool: PencilTool { canSwitchTool() ? tool : .pen }

    func install(on view: UIView) {
        hostView = view
        view.isMultipleTouchEnabled = true

        // Hover tilt/azimuth on the recognizer is iOS 16.4. Pencil hover needs
        // an M2 iPad Pro or newer, which never runs anything older, so
        // skipping the recognizer below 16.4 loses nothing on those devices.
        if #available(iOS 16.4, *) {
            let hover = UIHoverGestureRecognizer(target: self, action: #selector(hoverChanged(_:)))
            hover.allowedTouchTypes = [UITouch.TouchType.pencil.rawValue as NSNumber]
            view.addGestureRecognizer(hover)
        }
        let interaction = UIPencilInteraction()
        interaction.delegate = self
        view.addInteraction(interaction)
    }

    /// 0...1 over the Pencil's whole range. `force` is 1.0 at an average
    /// touch and a Pencil reaches ~4.17 (`maximumPossibleForce`), so clamping
    /// raw force at 1 saturated a quarter of the way in.
    private static func pressure(_ touch: UITouch) -> Double {
        let maximum = touch.maximumPossibleForce
        guard maximum > 0 else { return 0 }
        return min(max(Double(touch.force / maximum), 0), 1)
    }

    /// Barrel roll in radians: Apple Pencil Pro on iPadOS 17.5+, else 0.
    private static func roll(_ touch: UITouch) -> Double {
        if #available(iOS 17.5, *) { return Double(touch.rollAngle) }
        return 0
    }

    @objc private func hoverChanged(_ gr: UIHoverGestureRecognizer) {
        guard #available(iOS 16.4, *) else { return }
        guard activePens.isEmpty, let view = hostView else { return }
        guard let n = normalize?(gr.location(in: view)) else { return }
        lastPoint = n
        switch gr.state {
        case .began:
            openProximity(x: n.x, y: n.y)
            fallthrough
        case .changed:
            let azimuth = Double(gr.azimuthAngle(in: view))
            let altitude = Double(gr.altitudeAngle)
            var roll = 0.0
            if #available(iOS 17.5, *) { roll = Double(gr.rollAngle) }
            onPencil?("hover", n.x, n.y, 0, azimuth, altitude, roll, wireTool)
        case .ended, .cancelled, .failed:
            guard activePens.isEmpty else { return }
            closeProximity(x: n.x, y: n.y)
        default:
            break
        }
    }

    func handle(_ touches: Set<UITouch>, event: UIEvent?, ended: Bool) {
        guard hostView != nil else { return }
        for touch in touches where touch.type == .pencil {
            emitPen(touch, event: event, ended: ended)
        }
    }

    private func openProximity(x: Double, y: Double) {
        guard !proximityActive else { return }
        proximityActive = true
        onProximity?(true, x, y, wireTool)
    }

    private func closeProximity(x: Double, y: Double) {
        guard proximityActive else { return }
        proximityActive = false
        onProximity?(false, x, y, wireTool)
    }

    private func emitPen(_ touch: UITouch, event: UIEvent?, ended: Bool) {
        guard let view = hostView else { return }
        let id = UInt64(bitPattern: Int64(ObjectIdentifier(touch).hashValue))
        let loc = touch.location(in: view)
        guard let n = normalize?(loc) else { return }
        let (nx, ny) = (n.x, n.y)
        lastPoint = n

        let pressure = Self.pressure(touch)
        let azimuth = Double(touch.azimuthAngle(in: view))
        let altitude = Double(touch.altitudeAngle)
        let roll = Self.roll(touch)

        if !ended && !activePens.contains(id) {
            activePens.insert(id)
            openProximity(x: nx, y: ny)
            onPencil?("down", nx, ny, pressure, azimuth, altitude, roll, wireTool)
            return
        }

        if !ended {
            for c in event?.samples(for: touch) ?? [touch] {
                guard let cn = normalize?(c.location(in: view)) else { continue }
                onPencil?("move", cn.x, cn.y, Self.pressure(c),
                          Double(c.azimuthAngle(in: view)), Double(c.altitudeAngle),
                          Self.roll(c), wireTool)
            }
            return
        }

        defer { activePens.remove(id) }
        onPencil?("up", nx, ny, 0, azimuth, altitude, roll, wireTool)
        closeProximity(x: nx, y: ny)
        if pendingFlip {
            pendingFlip = false
            DispatchQueue.main.async { [weak self] in self?.flipTool() }
        }
    }

    /// Double-tap. Mid-stroke the flip waits for the lift, so a stroke never
    /// changes ends halfway.
    fileprivate func requestFlip() {
        guard canSwitchTool() else { return }
        if hasActivePen { pendingFlip.toggle(); return }
        flipTool()
    }

    private func flipTool() {
        tool = tool == .pen ? .eraser : .pen
        Log.info("pencil tool: \(tool.rawValue) (double-tap)")
        onToolChanged?(tool)
        // Hovering: re-announce proximity so the Mac flips the stylus now,
        // and the app's cursor shows the eraser before it touches.
        if proximityActive { onProximity?(true, lastPoint.x, lastPoint.y, wireTool) }
    }
}

extension InputCaptureEngine: UIPencilInteractionDelegate {
    /// iPadOS 17.5+ (Apple Pencil 2 and Pro).
    @available(iOS 17.5, *)
    func pencilInteraction(_ interaction: UIPencilInteraction,
                           didReceiveTap tap: UIPencilInteraction.Tap) {
        guard UIPencilInteraction.preferredTapAction != .ignore else { return }
        requestFlip()
    }

    /// Before iPadOS 17.5. Later systems call the method above instead.
    func pencilInteractionDidTap(_ interaction: UIPencilInteraction) {
        if #available(iOS 17.5, *) { return }
        guard UIPencilInteraction.preferredTapAction != .ignore else { return }
        requestFlip()
    }

    /// Apple Pencil Pro squeeze: one switch between Scroll and Draw mode per
    /// squeeze, on release. A touch already down keeps the mode it began in.
    @available(iOS 17.5, *)
    func pencilInteraction(_ interaction: UIPencilInteraction,
                           didReceiveSqueeze squeeze: UIPencilInteraction.Squeeze) {
        guard squeeze.phase == .ended,
              UIPencilInteraction.preferredSqueezeAction != .ignore,
              canScroll() else { return }
        pencilScrolls.toggle()
        Log.info("pencil mode: \(pencilScrolls ? "scroll" : "draw") (squeeze)")
        onPencilModeChanged?(pencilScrolls)
    }
}
