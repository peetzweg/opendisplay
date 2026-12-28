import SwiftUI
import VideoToolbox
import AVFoundation
import UIKit
import Combine

/// "iPad" or "iPhone" — so UI copy names the device the user is holding.
let deviceKind = UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"

/// Landing page — hosts the Mac app download and explains the two-app setup.
let macAppURL = URL(string: "https://opendisplay.app/")!

/// A public UIKit hosting controller supplies iPad pointer lock. The receiver
/// screen remains SwiftUI; the scene delegate keeps its scenePhase environment.
@main
final class OpenSidecarPhoneApp: UIResponder, UIApplicationDelegate {
    private var migratedScenes: [ReceiverSceneDelegate] = []
    func application(_ application: UIApplication,
                     didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        Log.info("receiver application launched")
        // SwiftUI's old scene configuration is persisted by iPadOS across
        // updates. A single-window app cannot destroy/reactivate that session;
        // migrate its existing UIWindowScene to the public hosting controller.
        DispatchQueue.main.async {
            for scene in application.connectedScenes.compactMap({ $0 as? UIWindowScene }) {
                guard !(scene.delegate is ReceiverSceneDelegate) else { continue }
                let delegate = ReceiverSceneDelegate()
                self.migratedScenes.append(delegate)
                scene.delegate = delegate
                delegate.install(in: scene)
                delegate.updatePhase(scene.activationState == .foregroundActive ? .active : .inactive)
                Log.info("receiver existing scene migrated")
            }
        }
        return true
    }
    func application(_ application: UIApplication,
                     configurationForConnecting session: UISceneSession,
                     options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        Log.info("receiver scene configuration requested")
        let config = UISceneConfiguration(name: "Receiver", sessionRole: session.role)
        config.sceneClass = UIWindowScene.self
        config.delegateClass = ReceiverSceneDelegate.self
        return config
    }
}

final class InputHostingController: UIHostingController<AnyView> {
    var wantsPointerLock = false {
        didSet {
            if wantsPointerLock != oldValue { setNeedsUpdateOfPrefersPointerLocked() }
        }
    }
    override var prefersPointerLocked: Bool { wantsPointerLock }
}

final class ReceiverSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var controller: InputHostingController?
    private let sceneState = ReceiverSceneState()
    func scene(_ scene: UIScene, willConnectTo session: UISceneSession,
               options: UIScene.ConnectionOptions) {
        Log.info("receiver scene connected: \(type(of: scene))")
        guard let scene = scene as? UIWindowScene else { return }
        install(in: scene)
    }
    func install(in scene: UIWindowScene) {
        let controller = InputHostingController(rootView: AnyView(
            ReceiverSceneRoot(state: sceneState)))
        let window = UIWindow(windowScene: scene)
        window.rootViewController = controller
        self.controller = controller
        self.window = window
        window.makeKeyAndVisible()
    }
    func updatePhase(_ phase: ScenePhase) {
        if phase != .active { controller?.wantsPointerLock = false }
        sceneState.phase = phase
    }
    func sceneDidBecomeActive(_ scene: UIScene) { updatePhase(.active) }
    func sceneWillResignActive(_ scene: UIScene) { updatePhase(.inactive) }
    func sceneDidEnterBackground(_ scene: UIScene) { updatePhase(.background) }
}

/// Keep the root view identity and receiver model stable across app switching.
final class ReceiverSceneState: ObservableObject {
    @Published var phase: ScenePhase = .inactive
}

struct ReceiverSceneRoot: View {
    @ObservedObject var state: ReceiverSceneState
    var body: some View { ReceiverScreen().environment(\.scenePhase, state.phase) }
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
    @AppStorage("metalRenderer") private var metalRenderer = false
    @AppStorage("hardwareInputEnabled") private var hardwareInputEnabled = false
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
                                   useMetal: metalRenderer,
                                   hardwareInputEnabled: hardwareInputEnabled && !showSettings
                                       && !showOnboarding && requiredUpdate == nil)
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
    @AppStorage("hardwareInputEnabled") private var hardwareInputEnabled = false
    @ObservedObject var receiver: StreamReceiver
    @Environment(\.dismiss) private var dismiss
    @AppStorage("showAnalytics") private var showAnalytics = false
    @AppStorage("metalRenderer") private var metalRenderer = false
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
                    Toggle(String(localized: "Keyboard & trackpad input", table: "InputStrings"), isOn: $hardwareInputEnabled)
                    KeyboardShortcutSettingsView()
                    TrackpadSettingsView()
                } header: {
                    Text(String(localized: "Input", table: "InputStrings"))
                } footer: {
                    Text(receiver.macSupportsHardwareInput
                         ? String(localized: "Input goes to your Mac only while this app is streaming in the foreground. Use the keyboard layout and input method selected on your Mac. Some iPadOS system shortcuts stay on the iPad.", table: "InputStrings")
                         : String(localized: "Connect to an updated Mac over USB to use the keyboard and trackpad. Touch remains available.", table: "InputStrings"))
                }

                Section {
                    Toggle("Performance overlay", isOn: $showAnalytics)
                    Toggle("Metal renderer (experimental)", isOn: $metalRenderer)
                } header: {
                    Text("Analytics")
                } footer: {
                    Text("The overlay shows FPS, bitrate, frame timing, stalls, and latency graphs at the bottom of the screen while streaming. The experimental Metal renderer decodes and presents frames manually — it adds decode and true on-glass latency metrics to the overlay, but in our measurements the system video layer displays frames faster. Leave it off unless you're debugging.")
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

/// Keep shortcut preferences separate from high-frequency receiver statistics.
struct KeyboardShortcutSettingsView: View {
    @AppStorage("swapCommandAndOption") private var swapCommandAndOption = false
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Toggle(String(localized: "Mac shortcut mode", table: "InputStrings"), isOn: $swapCommandAndOption)
            Text(String(localized: "Swap Command and Option only while controlling your Mac. Turn off to restore the usual keys. iPadOS may still reserve its own shortcuts.", table: "InputStrings"))
                .font(.caption).foregroundStyle(.secondary)
            if swapCommandAndOption {
                Text(String(localized: "Use Option instead of Command for Mac shortcuts: Option-Tab switches Mac apps; Option-Space opens Mac search; Option-C/V copies/pastes. Use Command for Mac Option shortcuts. Shift and Control keep their usual roles.", table: "InputStrings"))
                    .font(.caption)
            }
        }
    }
}

/// Own storage independently of receiver statistics, so slider drags keep focus.
struct TrackpadSettingsView: View {
    @AppStorage("trackpadPointerSpeed") private var pointerSpeed = TrackpadTuning.defaultPointerSpeed
    @AppStorage("trackpadScrollSpeed") private var scrollSpeed = TrackpadTuning.defaultScrollSpeed
    @AppStorage("trackpadReverseScroll") private var reverseScroll = false
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack { Text(String(localized: "Pointer speed", table: "InputStrings")); Spacer(); Text(String(format: "%.2f×", pointerSpeed)).monospacedDigit() }
            Slider(value: $pointerSpeed, in: 0.5...4, step: 0.05).accessibilityLabel(String(localized: "Pointer speed", table: "InputStrings"))
            HStack { Text(String(localized: "Scroll speed", table: "InputStrings")); Spacer(); Text(String(format: "%.2f×", scrollSpeed)).monospacedDigit() }
            Slider(value: $scrollSpeed, in: 0.15...2, step: 0.05).accessibilityLabel(String(localized: "Scroll speed", table: "InputStrings"))
            Toggle(String(localized: "Reverse scroll direction", table: "InputStrings"), isOn: $reverseScroll)
            Button(String(localized: "Reset trackpad settings", table: "InputStrings")) {
                pointerSpeed = TrackpadTuning.defaultPointerSpeed
                scrollSpeed = TrackpadTuning.defaultScrollSpeed
                reverseScroll = false
            }
        }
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
                ? VideoCapability(codec: "hevc", maxWidth: longSide, maxHeight: longSide,
                                  maxFrameRate: 60)
                : nil)
        receiver.setPanel(pixelsWide: w, pixelsHigh: h, scale: scale,
                          displayMaxFrameRate: displayMaxFrameRate,
                          limitsChanged: limitsChanged)
    }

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
    let hardwareInputEnabled: Bool

    func makeUIView(context: Context) -> VideoView {
        let view = VideoView(frame: .zero)
        view.backgroundColor = .black
        view.clipsToBounds = true   // a held frame can be larger than a folded screen
        view.isMultipleTouchEnabled = true
        view.receiver = receiver
        view.normalizeHardwarePoint = { [weak view] point in view?.normalized(point) }
        view.configureHardwareInput(receiver: receiver, enabled: hardwareInputEnabled)

        Log.info("video view: metal=\(useMetal)")
        if useMetal, let renderer = MetalVideoRenderer() {
            Log.info("metal renderer active")
            view.metalRenderer = renderer
            view.layer.addSublayer(renderer.metalLayer)
            receiver.onDecodedFrame = { [weak renderer] pixelBuffer, captureMs in
                renderer?.render(pixelBuffer, captureMs: captureMs)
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
            receiver.setOnFrameEnqueued { [weak hold] in hold?.noteFrame() }
        }

        view.inputEngine.normalize = { [weak view] point in view?.normalized(point) }
        view.inputEngine.onPencil = { [weak receiver] phase, x, y, pressure, azimuth, altitude in
            receiver?.sendPencil(phase: phase, x: x, y: y,
                                 pressure: pressure, azimuth: azimuth,
                                 altitude: altitude)
        }
        view.inputEngine.onProximity = { [weak receiver] entering, x, y in
            receiver?.sendProximity(entering: entering, x: x, y: y)
        }
        view.inputEngine.install(on: view)

        let pan = UIPanGestureRecognizer(target: view, action: #selector(VideoView.didTwoFingerPan(_:)))
        pan.allowedTouchTypes = [NSNumber(value: UITouch.TouchType.direct.rawValue)]
        pan.minimumNumberOfTouches = 2
        pan.maximumNumberOfTouches = 2
        view.addGestureRecognizer(pan)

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
        uiView.configureHardwareInput(receiver: receiver, enabled: hardwareInputEnabled)
        uiView.setNeedsLayout()
    }

    static func dismantleUIView(_ uiView: VideoView, coordinator: ()) {
        uiView.dismantleHardwareInput()
    }

    final class VideoView: HardwareInputCaptureView {
        weak var receiver: StreamReceiver?
        var metalRenderer: MetalVideoRenderer?
        /// AVSampleBufferDisplayLayer path, iPhone only: keeps a ProMotion
        /// panel at 120 Hz while this view shows a moving picture.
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
                layer.sublayers?.first?.frame = videoRect() ?? bounds
            }
            CATransaction.commit()
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            if cursorLayer.superlayer == nil { layer.addSublayer(cursorLayer) }
            updateCursorLayout()
            CATransaction.commit()
            // Rotation diagnostics — one line per layout change.
            let video = receiver?.videoSize ?? .zero
            let line = "layout: bounds=\(Int(bounds.width))x\(Int(bounds.height))"
                + " video=\(Int(video.width))x\(Int(video.height))"
                + " layer=\(Int(layer.sublayers?.first?.frame.width ?? -1))x\(Int(layer.sublayers?.first?.frame.height ?? -1))"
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

        @objc func didTwoFingerPan(_ recognizer: UIPanGestureRecognizer) {
            guard let video = receiver?.videoSize, video != .zero else { return }
            switch recognizer.state {
            case .began:
                twoFingerActive = true
                lastPan = .zero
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
                let scale = (videoRect()?.width ?? bounds.width) / video.width
                // Deltas in video pixels, natural-scrolling direction.
                receiver?.sendScroll(dx: (t.x - lastPan.x) / scale,
                                     dy: (t.y - lastPan.y) / scale)
                lastPan = t
            default:
                twoFingerActive = false
            }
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
        private let holdDelay: TimeInterval = 0.12
        private var pendingDownPoint: CGPoint = .zero

        /// Emit the withheld `began`, at the point the finger first landed so a
        /// drag starts where the user touched rather than where slop was crossed.
        private func commitPendingDown() {
            guard let p = pendingDown, !downSent else { return }
            downSent = true
            holdTimer?.cancel()
            holdTimer = nil
            receiver?.sendTouch(phase: "began", x: p.x, y: p.y)
        }

        /// Drop the press without a trace. Nothing reached the Mac, so there is
        /// no button to release and no click to suppress.
        private func discardPendingDown() {
            pendingDown = nil
            downSent = false
            holdTimer?.cancel()
            holdTimer = nil
        }

        private func send(_ phase: String, _ touches: Set<UITouch>, _ event: UIEvent?) {
            let fingers = touches.filter { isFinger($0) }
            guard !fingers.isEmpty else { return }
            // Ignore single-finger events while a two-finger gesture runs,
            // and end the click if a second finger joins mid-press.
            if twoFingerActive || (event?.allTouches?.filter { isFinger($0) }.count ?? 1) > 1 {
                if downSent {
                    receiver?.sendTouch(phase: "cancelled", x: lastNorm.x, y: lastNorm.y)
                }
                discardPendingDown()
                return
            }
            guard let touch = fingers.first,
                  let norm = normalized(touch.location(in: self)) else { return }
            lastNorm = norm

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

            if phase == "moved", let event {
                // Forward every coalesced sample so the Mac gets the full-rate
                // drag, then UIKit's predicted touch so the cursor leads toward
                // where the finger will be (~1 frame of perceived latency back;
                // corrected by the next real sample).
                for t in event.samples(for: touch) {
                    if let n = normalized(t.location(in: self)) {
                        lastNorm = n
                        receiver?.sendTouch(phase: "moved", x: n.x, y: n.y)
                    }
                }
                if let predicted = event.predictedTouches(for: touch)?.last,
                   let n = normalized(predicted.location(in: self)) {
                    receiver?.sendTouch(phase: "moved", x: n.x, y: n.y)
                }
                return
            }
            receiver?.sendTouch(phase: phase, x: norm.x, y: norm.y)
        }

        private func sendPencilAsTouch(_ phase: String, _ touches: Set<UITouch>, _ event: UIEvent?) {
            guard let touch = touches.first,
                  let norm = normalized(touch.location(in: self)) else { return }
            lastNorm = norm
            if phase == "moved", let event {
                for t in event.samples(for: touch) {
                    if let n = normalized(t.location(in: self)) {
                        lastNorm = n
                        receiver?.sendTouch(phase: "moved", x: n.x, y: n.y)
                    }
                }
                if let predicted = event.predictedTouches(for: touch)?.last,
                   let n = normalized(predicted.location(in: self)) {
                    receiver?.sendTouch(phase: "moved", x: n.x, y: n.y)
                }
                return
            }
            receiver?.sendTouch(phase: phase, x: norm.x, y: norm.y)
        }

        private func routeTouches(_ phase: String, _ touches: Set<UITouch>, _ event: UIEvent?, ended: Bool) {
            let pointerHandled = forwardPointerTouches(phase, touches, event)
            let touches = pointerHandled ? touches.filter { $0.type != .indirectPointer } : touches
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

// MARK: - Apple Pencil capture

/// Captures Apple Pencil hover and stroke on a host view.
/// Finger touches stay on VideoView's existing `touch` wire path.
///
/// TODO: Capture Apple Pencil Pro barrel roll (UIKit rollAngle, iOS 17.5+) once
/// hardware is available for testing.
final class InputCaptureEngine: NSObject {
    var onPencil: ((_ phase: String, _ x: Double, _ y: Double,
                    _ pressure: Double, _ azimuth: Double, _ altitude: Double) -> Void)?
    var onProximity: ((_ entering: Bool, _ x: Double, _ y: Double) -> Void)?

    /// True while at least one pen contact is on the glass (palm rejection).
    var hasActivePen: Bool { !activePens.isEmpty }

    /// Map a point in the host view to normalized video coordinates.
    var normalize: ((CGPoint) -> (x: Double, y: Double)?)?

    private weak var hostView: UIView?
    private var activePens: Set<UInt64> = []
    private var proximityActive = false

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
    }

    @objc private func hoverChanged(_ gr: UIHoverGestureRecognizer) {
        guard #available(iOS 16.4, *) else { return }
        guard activePens.isEmpty, let view = hostView else { return }
        guard let n = normalize?(gr.location(in: view)) else { return }
        switch gr.state {
        case .began:
            openProximity(x: n.x, y: n.y)
            fallthrough
        case .changed:
            let azimuth = Double(gr.azimuthAngle(in: view))
            let altitude = Double(gr.altitudeAngle)
            onPencil?("hover", n.x, n.y, 0, azimuth, altitude)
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
        onProximity?(true, x, y)
    }

    private func closeProximity(x: Double, y: Double) {
        guard proximityActive else { return }
        proximityActive = false
        onProximity?(false, x, y)
    }

    private func emitPen(_ touch: UITouch, event: UIEvent?, ended: Bool) {
        guard let view = hostView else { return }
        let id = UInt64(bitPattern: Int64(ObjectIdentifier(touch).hashValue))
        let loc = touch.location(in: view)
        guard let n = normalize?(loc) else { return }
        let (nx, ny) = (n.x, n.y)

        let pressure = min(Double(touch.force), 1.0)
        let azimuth = Double(touch.azimuthAngle(in: view))
        let altitude = Double(touch.altitudeAngle)

        if !ended && !activePens.contains(id) {
            activePens.insert(id)
            openProximity(x: nx, y: ny)
            emitPencil("down", x: nx, y: ny, pressure: pressure,
                       azimuth: azimuth, altitude: altitude)
            return
        }

        if !ended {
            for c in event?.samples(for: touch) ?? [touch] {
                guard let cn = normalize?(c.location(in: view)) else { continue }
                emitPencil("move", x: cn.x, y: cn.y,
                           pressure: min(Double(c.force), 1.0),
                           azimuth: Double(c.azimuthAngle(in: view)),
                           altitude: Double(c.altitudeAngle))
            }
            return
        }

        defer { activePens.remove(id) }
        emitPencil("up", x: nx, y: ny, pressure: 0,
                   azimuth: azimuth, altitude: altitude)
        closeProximity(x: nx, y: ny)
    }

    private func emitPencil(_ phase: String, x: Double, y: Double,
                            pressure: Double, azimuth: Double, altitude: Double) {
        onPencil?(phase, x, y, pressure, azimuth, altitude)
    }
}
