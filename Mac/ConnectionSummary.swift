import Foundation

/// The one-line state in the footer of the menu bar window. A session exists
/// from the first dial on, so counting sessions would report a device that
/// never answered as connected (#637).
enum ConnectionSummary: Equatable {
    case idle
    case waiting
    case connected(Int)

    /// - statuses: the status of every session, without those that failed to
    ///   start: nothing is dialing for them anymore.
    init(statuses: [String]) {
        let connected = statuses.filter(Self.isConnected).count
        if connected > 0 {
            self = .connected(connected)
        } else {
            self = statuses.isEmpty ? .idle : .waiting
        }
    }

    /// Whether a session with this status has its device on the line. Also
    /// decides the green dot of the device's row, so row and footer agree.
    static func isConnected(_ status: String) -> Bool {
        ["Connected", "Extending", "Mirroring"].contains { status.hasPrefix($0) }
    }

    var text: String {
        switch self {
        case .idle: return "Idle"
        case .waiting: return "Waiting for a device"
        case .connected(let count): return "\(count) device\(count == 1 ? "" : "s") connected"
        }
    }
}
