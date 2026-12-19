import AppKit
import ServiceManagement
import SwiftUI

// "Open at login" for the sender and the Mac receiver (#11, #376). Shared by
// both apps; the receiver's floor is macOS 12, so everything here is gated
// on SMAppService's macOS 13.

/// The app's own login item, as macOS has it registered. Login Items in
/// System Settings can switch it off behind the app's back, so this is read
/// from the system each time rather than kept as a preference.
@available(macOS 13.0, *)
enum LaunchAtLogin {
    enum State: Equatable {
        case off
        case on
        /// Registered, but switched off under Login Items: it opens at login
        /// once the user allows it there.
        case needsApproval

        init(_ status: SMAppService.Status) {
            switch status {
            case .enabled: self = .on
            case .requiresApproval: self = .needsApproval
            // mainApp reports notFound before its first registration on some
            // macOS versions.
            case .notRegistered, .notFound: self = .off
            @unknown default: self = .off
            }
        }

        var toggleIsOn: Bool { self != .off }
    }

    enum Action: Equatable { case register, unregister, none }

    /// What flipping the toggle asks of SMAppService. Registering again
    /// does not get past the user's switch in System Settings, so a pending
    /// approval is left to the row's button.
    static func action(turnOn: Bool, from state: State) -> Action {
        switch (turnOn, state) {
        case (true, .off): return .register
        case (false, .on), (false, .needsApproval): return .unregister
        default: return .none
        }
    }
}

/// The settings row: a toggle, plus where to allow it when Login Items has
/// it switched off.
@available(macOS 13.0, *)
struct LaunchAtLoginToggle: View {
    @State private var state = LaunchAtLogin.State(SMAppService.mainApp.status)
    @State private var failure: String?

    /// The name Login Items lists the app under.
    private var appName: String {
        FileManager.default.displayName(atPath: Bundle.main.bundlePath)
            .replacingOccurrences(of: ".app", with: "")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Toggle("Open at login", isOn: Binding(get: { state.toggleIsOn }, set: apply))
            if state == .needsApproval {
                HStack(alignment: .firstTextBaseline) {
                    Text("Switched off in System Settings. Allow \(appName) under Login Items for it to open at login.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button("Open Login Items") { SMAppService.openSystemSettingsLoginItems() }
                        .controlSize(.small)
                }
            }
            if let failure {
                Text(failure)
                    .font(.caption)
                    .foregroundStyle(.red)
            }
        }
        .onAppear(perform: refresh)
        // Back from System Settings, where the user may have flipped it.
        .onReceive(NotificationCenter.default.publisher(
            for: NSApplication.didBecomeActiveNotification)) { _ in refresh() }
    }

    private func refresh() {
        state = LaunchAtLogin.State(SMAppService.mainApp.status)
    }

    private func apply(_ turnOn: Bool) {
        failure = nil
        let action = LaunchAtLogin.action(turnOn: turnOn, from: state)
        do {
            switch action {
            case .register: try SMAppService.mainApp.register()
            case .unregister: try SMAppService.mainApp.unregister()
            case .none: break
            }
        } catch {
            failure = "macOS did not accept the change: \(error.localizedDescription)"
            Log.info("open at login: \(action) failed: \(error)")
        }
        refresh()
        if action != .none { Log.info("open at login: \(action) → \(state)") }
    }
}
