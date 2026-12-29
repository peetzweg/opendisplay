// Extension compiled in the AppleScreenSharing module so touch sessions
// never send the pointer nudges used by a regular remote desktop viewer.
extension AppleScreenSharingBackend {
    @_spi(Diagnostics) public mutating func disablePointerNudges() {
        sessionTiming.pointerNudgeDelays = []
    }
}
