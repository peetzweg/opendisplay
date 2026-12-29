import ARDProtocol

// Extension compiled in the AppleScreenSharing module so touch sessions
// never send the pointer nudges used by a regular remote desktop viewer.
extension AppleScreenSharingBackend {
    @_spi(Diagnostics) public mutating func disablePointerNudges() {
        sessionTiming.pointerNudgeDelays = []
    }
}

// After the first layout the video already comes from OpenDisplay. Suspending
// the session would suppress input as well, so stop just the automatic frames.
extension ARDSession {
    @_spi(Diagnostics) public func stopDesktopUpdates() {
        core.connection.send(ClientMessage.autoFramebufferUpdate(
            interval: nil, width: core.serverInit.framebufferWidth, height: core.serverInit.framebufferHeight))
    }

    // Keep the standard control channel's 15 s silence watchdog meaningful.
    @_spi(Diagnostics) public func requestLivenessPixel() {
        core.connection.send(ClientMessage.framebufferUpdateRequest(
            incremental: false, x: 0, y: 0, width: 1, height: 1))
    }
}
