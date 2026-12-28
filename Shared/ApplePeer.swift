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

    // One browser on main, multiple per-device dial queues. Replace the
    // snapshot on every browse update so disappeared services are forgotten.
    private static let lock = NSLock()
    private static var routes = [NWEndpoint: (peer: NWInterface, cable: Bool)]()

    static func update(_ results: Set<NWBrowser.Result>) {
        var next = [NWEndpoint: (peer: NWInterface, cable: Bool)]()
        for result in results {
            if let peer = result.interfaces.first(where: isPeer) {
                next[result.endpoint] = (peer, result.interfaces.contains(where: DirectCable.isDirectLink))
            }
        }
        lock.lock()
        routes = next
        lock.unlock()
    }

    static func selected(_ endpoint: NWEndpoint, mobile: Bool) -> NWInterface? {
        guard peer else { return nil }
        lock.lock()
        defer { lock.unlock() }
        guard let route = routes[endpoint],
              preferPeer(detachedMobile: mobile, cableAdvertised: route.cable) else { return nil }
        return route.peer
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
