import SwiftUI

// MARK: - Receiver panel (issues #82/#17)

/// The receiver-mode sections of the panel: live status, the advertised
/// name, and how-to copy. Lives inside the shared grouped Form.
struct ReceiverSections: View {
    @ObservedObject var controller: ReceiverController
    @AppStorage("showAnalytics") private var showAnalytics = false
    @AppStorage(PortalInjector.enabledKey) private var sharedInput = false
    @AppStorage(ReceiverVideoView.ownMouseKey) private var ownMouse = true
    @AppStorage(ReceiverVideoView.ownKeyboardKey) private var ownKeyboard = true
    @AppStorage(ReceiverVideoView.keysOffCableKey) private var keysOffCable = false
    @State private var confirmingSharedInputOff = false

    var body: some View {
        // The receiver exists only while receiver mode is on; observed in a
        // subview because nested ObservableObjects don't republish.
        if let receiver = controller.receiver {
            ReceiverStatusSection(receiver: receiver, controller: controller)
        }

        Section {
            ReceiverNameField { controller.setAdvertisedName($0) }
        } header: {
            Text("Name")
        } footer: {
            SectionFooter("How this Mac appears in the other Mac's Devices list.")
        }

        Section {
            Toggle("Use this Mac's mouse on the stream", isOn: $ownMouse)
            Toggle("Use this Mac's keyboard on the stream", isOn: $ownKeyboard)
            if ownKeyboard {
                Toggle("Also over WiFi (not encrypted)", isOn: $keysOffCable)
            }
        } footer: {
            SectionFooter("Point, click, right-click, drag and scroll on the other Mac's display with this Mac's own trackpad or mouse. With an older OpenDisplay on the other Mac, only clicks, drags and scrolling work. While the video window is in front and the pointer is over it (anywhere in full screen), this Mac's keys type on the other Mac, shortcuts included; Command-Shift-Escape pauses and resumes that. Keystrokes are sent unencrypted, so they go over a direct cable only unless you allow WiFi; anyone on the same network could read what you type, passwords included.")
        }

        Section {
            Toggle("Shared mouse and keyboard", isOn: Binding(
                get: { sharedInput },
                set: { on in
                    if !on, controller.sharedInputOffNeedsConfirmation {
                        confirmingSharedInputOff = true
                    } else {
                        sharedInput = on
                    }
                }))
                .onChange(of: sharedInput) { controller.sharedInputChanged($0) }
                .alert("Turn off Shared mouse and keyboard?", isPresented: $confirmingSharedInputOff) {
                    Button("Turn Off", role: .destructive) { sharedInput = false }
                    Button("Cancel", role: .cancel) {}
                } message: {
                    Text("You are using the other Mac's mouse and keyboard right now. With this off they stop working here, and turning it on again takes a mouse or keyboard connected to this Mac.")
                }
            if sharedInput {
                // The same row the sending Mac shows for its permissions.
                let granted = !controller.sharedInputNeedsPermission
                HStack(alignment: .firstTextBaseline) {
                    Image(systemName: granted ? "checkmark.circle.fill" : "xmark.circle.fill")
                        .foregroundStyle(granted ? .green : .red)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Accessibility")
                        if !granted {
                            Text("Required for the other Mac's mouse and keyboard to work here.")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                    Spacer()
                    if !granted {
                        Button("Grant…") { controller.requestSharedInputPermission() }
                            .controlSize(.small)
                            .help("Ask macOS for this permission. If the system dialog was already dismissed once, this registers the app under Accessibility in System Settings; flip the toggle there.")
                        Button("Open Settings") {
                            if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") {
                                NSWorkspace.shared.open(url)
                            }
                        }
                        .controlSize(.small)
                    }
                }
            }
        } footer: {
            SectionFooter("Use this Mac with the other Mac's mouse and keyboard: push the pointer against an edge of the OpenDisplay window for a moment, the top edge in full screen. Works over a direct cable between the two Macs. Control-Option-Command-Escape on the other Mac takes them back.")
        }

        Section {
            Toggle("Performance overlay", isOn: $showAnalytics)
        } footer: {
            SectionFooter("FPS, bitrate, frame timing, and latency graphs at the bottom of the video window while streaming — the same HUD the iPhone app has.")
        }

        Section("How to connect") {
            // OpenDisplay's own mark. (The symbol that was here,
            // "macbook.and.macbook", is missing on macOS 13: no icon.)
            ConnectStep("Install and open OpenDisplay on the device whose screen you want to extend.") {
                // Drawn at 19 x 15 pt for the menu bar; here at the size
                // its neighbors have in this smaller text.
                Image("OpenDisplaySymbol")
                    .resizable()
                    .aspectRatio(contentMode: .fit)
                    .frame(width: 16)
            }
            ConnectStep("With both on the same network, this Mac appears in its Devices list — click Connect there.") {
                Image(systemName: "wifi")
            }
            ConnectStep("The stream opens in a window here — use the green traffic light for full screen.") {
                Image(systemName: "arrow.up.left.and.arrow.down.right")
            }
        }
        .font(.subheadline)
    }
}

/// One "How to connect" row. The icons share one column width, so the
/// texts start at the same place whatever each icon measures.
private struct ConnectStep<Icon: View>: View {
    let text: String
    let icon: Icon

    init(_ text: String, @ViewBuilder icon: () -> Icon) {
        self.text = text
        self.icon = icon()
    }

    var body: some View {
        Label {
            Text(text)
        } icon: {
            icon.frame(width: 18)
        }
    }
}

/// A section's explanatory text, starting where the rows' own text starts.
/// Left alone, the grouped form centers a footer by its width, so a long
/// one began at the section's edge and a shorter one somewhere inside it.
private struct SectionFooter: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 10)
    }
}

/// Live state of the running receiver: connection, stream format, and any
/// compatibility signal from the connected Mac.
private struct ReceiverStatusSection: View {
    @ObservedObject var receiver: StreamReceiver
    let controller: ReceiverController

    var body: some View {
        Section("This Mac as a display") {
            HStack(alignment: .firstTextBaseline) {
                Circle()
                    .fill(receiver.connected ? Color.green : Color.orange)
                    .frame(width: 9, height: 9)
                VStack(alignment: .leading, spacing: 2) {
                    Text(receiver.connected ? "Connected" : "Waiting for a computer…")
                    // The port matters on a Mac (firewall prompts), so the
                    // idle caption names it instead of repeating the status.
                    Text(receiver.connected || receiver.status != "Ready to connect"
                         ? receiver.status : "Listening on port 9000")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                if controller.streaming {
                    Button("Show Window") { controller.showWindow() }
                        .controlSize(.small)
                        .help("Bring the video window back if you closed it — the stream keeps running either way.")
                }
            }
            if receiver.videoSize != .zero {
                // Not LabeledContent: that is macOS 13, the app runs on 12.
                HStack {
                    Text("Stream")
                    Spacer()
                    Text("\(Int(receiver.videoSize.width))×\(Int(receiver.videoSize.height)) @ \(receiver.fps) fps")
                        .foregroundColor(.secondary)
                }
            }
            if let message = peerMessage {
                Label(message, systemImage: "exclamationmark.triangle")
                    .font(.caption)
                    .foregroundStyle(.orange)
            }
        }
    }

    /// Compatibility copy from the sender (issue #132) — surfaced inline;
    /// the Mac app has Sparkle, so there is no blocking gate like on iOS.
    private var peerMessage: String? {
        switch receiver.peerSignal {
        case let .updateReceiver(message, _): return message
        case let .updateMac(message): return message
        case nil: return nil
        }
    }
}

/// The advertised-name editor — kept out of any high-frequency observed
/// object so streaming updates can't rebuild it mid-edit (same reasoning as
/// the iOS DeviceNameField).
private struct ReceiverNameField: View {
    @AppStorage("receiverName") private var name = Host.current().localizedName ?? "Mac"
    let onChange: (String) -> Void

    var body: some View {
        TextField("Name", text: $name)
            // The single-value onChange: the two-value form is macOS 14.
            .onChange(of: name, perform: onChange)
    }
}
