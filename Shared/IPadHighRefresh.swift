import Foundation

/// Opt in through the existing H.264 capability, scoped to the cable.
enum IPadHighRefresh {
    static let key = "experimentalIPadUSB120"

    static func offer(enabled: Bool, usb: Bool, device: String,
                      panel: Int, hardwareDecode: Bool) -> Int {
        guard enabled, usb, device == "iPad", panel >= 120, hardwareDecode else { return 60 }
        return 120
    }
}
