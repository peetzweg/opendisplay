import Foundation
import Network

/// Include peer links in discovery only after explicit opt-in. An interface
/// name is a routing hint and never proof of a trusted peer.
enum ApplePeer {
    static let peerKey = "wireless.applePeer"
    static var peer: Bool { UserDefaults.standard.bool(forKey: peerKey) }
    static func isPeerName(_ name: String) -> Bool {
        name.hasPrefix("awdl") || name.hasPrefix("llw")
    }

    static func preferPeer(detachedMobile: Bool, cableAdvertised: Bool) -> Bool {
        detachedMobile || !cableAdvertised
    }

    static func isPeer(_ interface: NWInterface) -> Bool {
        isPeerName(interface.name)
    }

    static func peerInterface(_ path: NWPath?) -> NWInterface? {
        guard let path, path.availableInterfaces.count == 1,
              let link = path.availableInterfaces.first, isPeer(link) else { return nil }
        return link
    }
}
