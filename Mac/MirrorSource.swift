import AppKit
import ScreenCaptureKit
import SwiftUI

enum MirrorSource {
    static let key = "mirrorSourceUUID"
    static let followMain = "main"

    static func uuid(_ id: CGDirectDisplayID) -> String? {
        guard CGDisplayVendorNumber(id) != 0x5043,
              let uuid = CGDisplayCreateUUIDFromDisplayID(id)?.takeRetainedValue() else { return nil }
        return CFUUIDCreateString(nil, uuid) as String
    }

    static func resolve(_ choice: String, main: CGDirectDisplayID,
                        available: [CGDirectDisplayID: String]) -> CGDirectDisplayID? {
        if choice == followMain { return available[main] == nil ? nil : main }
        let matches = available.filter { $0.value == choice }
        return matches.count == 1 ? matches.first?.key : nil
    }

    static func choose(_ displays: [SCDisplay]) -> SCDisplay? {
        let choice = UserDefaults.standard.string(forKey: key) ?? followMain
        let available = Dictionary(uniqueKeysWithValues: displays.compactMap { display in
            uuid(display.displayID).map { (display.displayID, $0) }
        })
        guard let id = resolve(choice, main: CGMainDisplayID(), available: available) else { return nil }
        return displays.first { $0.displayID == id }
    }
}

struct MirrorSourcePicker: View {
    let restart: () -> Void
    @AppStorage(MirrorSource.key) private var choice = MirrorSource.followMain
    @State private var screens = NSScreen.screens

    var body: some View {
        let items = screens.compactMap { screen -> (id: String, label: String)? in
            guard let id = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID,
                  let uuid = MirrorSource.uuid(id) else { return nil }
            return (uuid, "\(screen.localizedName) · \(Int(screen.frame.width))×\(Int(screen.frame.height))")
        }
        let unique = items.filter { item in items.filter { $0.id == item.id }.count == 1 }
        Picker("Mirror display", selection: $choice) {
            Text("Main display").tag(MirrorSource.followMain)
            ForEach(unique, id: \.id) { item in Text(item.label).tag(item.id) }
            if choice != MirrorSource.followMain && !unique.contains(where: { $0.id == choice }) {
                Text("Unavailable").tag(choice)
            }
        }
        .onChange(of: choice) { restart() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didChangeScreenParametersNotification)) { _ in
            screens = NSScreen.screens
        }
    }
}
