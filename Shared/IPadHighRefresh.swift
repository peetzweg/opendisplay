import Foundation

/// Opt in through the existing H.264 capability, with independent USB and WiFi preferences.
enum IPadHighRefresh {
    static let key = "experimentalIPadUSB120"
    static let wifiKey = "experimentalIPadWiFi120"

    static func offer(enabled: Bool, usb: Bool, device: String,
                      panel: Int, hardwareDecode: Bool, wifi: Bool = false, wirelessEnabled: Bool = false) -> Int {
        let requested = usb ? enabled : (wifi && wirelessEnabled)
        guard requested, device == "iPad", panel >= 120, hardwareDecode else { return 60 }
        return 120
    }
}
