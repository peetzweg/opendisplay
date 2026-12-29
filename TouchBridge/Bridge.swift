import AppKit
@_spi(Diagnostics) import AppleScreenSharing
import RemoteDesktopCore
import RemoteDesktopTransport

// This helper has no configurable destination, remote fallback or datagram path.
private struct LocalScreenSharing: TransportProvider {
    let peer = Endpoint(host: "127.0.0.1", port: 5900)
    let isTunnelled = false
    let supportsDatagrams = false

    func openStream(port: UInt16) async throws -> any ByteStream {
        guard port == peer.port else { throw TransportError.closed }
        let stream = try await TCPByteStream.connect(to: peer, timeout: .seconds(5))
        guard !stream.usesProxy, stream.connectedPeer == peer else {
            await stream.close()
            throw TransportError.closed
        }
        return stream
    }

    func openDatagramChannel(_ options: DatagramOptions) async throws -> any DatagramChannel {
        throw TransportError.unsupported(detail: "Local touch uses a single TCP connection.")
    }
}

@main struct Bridge {
    @MainActor static func main() async {
        guard #available(macOS 27.3, *), CommandLine.arguments.count == 2,
            let id = UInt32(CommandLine.arguments[1]),
            id != CGMainDisplayID(), CGDisplayIsActive(id) != 0,
            NSScreen.screens.contains(where: {
                $0.localizedName.hasPrefix("OpenDisplay")
                    && ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?
                        .uint32Value == id
            }), let mode = CGDisplayCopyDisplayMode(id)
        else { return }
        var backend = AppleScreenSharingBackend()
        backend.loginTypes = [.askToControl]
        backend.disablePointerNudges()
        backend.handshakeTimeout = .seconds(65)
        let request = ConnectionRequest(
            options: SessionOptions(
                mode: .require(.standard),
                wantsAudio: false, wantsClipboard: false, clientName: "OpenDisplay Touch",
                requiresEncryption: true),
            transport: LocalScreenSharing(),
            prompts: StaticPromptHandler(username: "OpenDisplay Touch", password: ""))
        guard let session = try? await backend.connect(request) else {
            FileHandle.standardOutput.write(Data("login\n".utf8))
            return
        }
        await forward(session, id, mode)
        await session.disconnect()
    }

    @MainActor static func forward(_ session: any RemoteSession, _ id: UInt32, _ mode: CGDisplayMode) async {
        try? await Task.sleep(for: .seconds(1))
        let layout = session.layout
        guard let target = layout.displays.first(where: { $0.id.rawValue == id && $0.state == .live }),
            target.pixelSize.width == mode.pixelWidth, target.pixelSize.height == mode.pixelHeight,
            (session.capabilities.touch.value?.maximumContacts ?? 0) >= 2
        else {
            FileHandle.standardOutput.write(Data("match\n".utf8))
            return
        }
        let bounds = CGDisplayBounds(id)
        func valid() -> Bool {
            session.state == .connected && id != CGMainDisplayID() && CGDisplayIsActive(id) != 0
                && CGDisplayBounds(id) == bounds && session.layout.generation == layout.generation
                && session.capabilities.touch.isAvailable
        }
        func send(_ points: [TouchContact]) {
            let contacts = points.map { p in
                TouchEvent.Contact(
                    id: p.slot,
                    position: PixelPoint(
                        x: p.x * Double(mode.pixelWidth - 1), y: p.y * Double(mode.pixelHeight - 1)),
                    phase: p.phase == .up || p.phase == .cancelled ? .lifted : .touching)
            }
            session.input.send(
                .touch(
                    TouchEvent(display: target.id, contacts: contacts, layoutGeneration: layout.generation)))
        }
        var sequence = TouchSequence()
        guard valid(), let local = session as? ARDSession else { return }
        local.stopDesktopUpdates()
        // Keep the input-only helper responsive while its desktop stream is
        // idle. The activity ends with this session and permits idle sleep.
        let activity = ProcessInfo.processInfo.beginActivity(
            options: .userInitiatedAllowingIdleSystemSleep, reason: "Forward USB touch input")
        defer { ProcessInfo.processInfo.endActivity(activity) }
        let decoder = JSONDecoder()
        // A session may be revoked or a display removed while no fingers are down.
        let monitor = Task { @MainActor in
            var lastProbe = ContinuousClock.now
            while !Task.isCancelled {
                do { try await Task.sleep(for: .seconds(1)) } catch { return }
                if !valid() {
                    await session.disconnect()
                    exit(0)
                }
                if ContinuousClock.now - lastProbe >= .seconds(5) {
                    local.requestLivenessPixel()
                    lastProbe = .now
                }
            }
        }
        defer { monitor.cancel() }
        FileHandle.standardOutput.write(Data("ready\n".utf8))
        do {
            for try await line in FileHandle.standardInput.bytes.lines {
                guard valid(), line.utf8.count <= 1024,
                    let points = try? decoder.decode([TouchContact].self, from: Data(line.utf8)),
                    sequence.accept(points)
                else { break }
                send(points)
            }
        } catch {}
        if valid(), !sequence.active.isEmpty {
            send(sequence.active.values.map { TouchContact(slot: $0.slot, x: $0.x, y: $0.y, phase: .up) })
            try? await Task.sleep(for: .milliseconds(50))
        }
    }
}
