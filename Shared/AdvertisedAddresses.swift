// Compiled into the Mac sender, the Mac receiver and iOS (Shared/).

/// What the live session was last told in `hello.addrs` (PROTOCOL.md 6.4), so
/// a receiver notices its addresses changing mid-session (a cable plugged or
/// pulled) and tells the sender again.
///
/// Only a hello on the live session connection counts. A newcomer still
/// proving itself (a dial-race twin, a sender's cable probe) gets a
/// provisional hello with the current list too, but the session does not see
/// it: counting it would mark a change as told that the session never heard.
struct AdvertisedAddresses {
    private(set) var toldSession: [String] = []

    /// A hello carrying `addrs` went out, on the live session connection or
    /// to a newcomer.
    mutating func helloSent(_ addrs: [String], toLiveSession: Bool) {
        if toLiveSession { toldSession = addrs }
    }

    /// The periodic check: the session needs a fresh hello when this machine
    /// is reachable on something other than what the session was told.
    func sessionNeedsHello(reachableNow: [String]) -> Bool {
        reachableNow != toldSession
    }
}
