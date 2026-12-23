import Foundation

/// Decides whether a Bonjour service (or the session started from it) and a
/// USB device are the same hardware. Names are not unique: iOS 16+ gives apps
/// the generic "iPad" instead of the user's device name, which is also the
/// default USB name of any other iPad (#634).
enum DeviceIdentity {
    /// - serviceIDs: install ids known for the service, from its TXT record
    ///   or a hello. Empty for old receivers and results without TXT.
    /// - installIDs: install id learned from each USB device, by udid.
    static func matches(serviceIDs: [String], serviceName: String?,
                        udid: String, usbName: String?,
                        installIDs: [String: String]) -> Bool {
        if let own = installIDs[udid], serviceIDs.contains(own) { return true }
        if belongsToAnotherDevice(serviceIDs: serviceIDs, udid: udid, installIDs: installIDs) {
            return false
        }
        guard let serviceName else { return false }
        return usbName == serviceName
    }

    /// One of the ids was learned from a different USB device and none from
    /// this one, so an equal name is a coincidence.
    static func belongsToAnotherDevice(serviceIDs: [String], udid: String,
                                       installIDs: [String: String]) -> Bool {
        if let own = installIDs[udid], serviceIDs.contains(own) { return false }
        return installIDs.contains { $0.key != udid && serviceIDs.contains($0.value) }
    }
}
