// MacSender — captures a display, H.264-encodes it, streams it to the phone.
//
// Milestone 1 (mirror):  capture the main display.
// Milestone 2 (extend):  create a CGVirtualDisplay sized to the phone panel
//                        (announced by the phone in a "hello" message) and
//                        capture that — macOS gains a true second monitor.
//
// Pipeline:  ScreenCaptureKit -> VideoToolbox (H.264) -> framed TCP
// Roles: the PHONE listens, the MAC connects (required for usbmux/USB).
//
// Wire protocol, Mac -> phone:   [4-byte big-endian length][Annex B payload]
//   (keyframes prefixed with SPS+PPS, NALUs delimited by 00 00 00 01)
// Wire protocol, phone -> Mac:   [4-byte big-endian length][JSON message]
//   e.g. {"type":"hello","pixelsWide":2556,"pixelsHigh":1179,"scale":3}

import ScreenCaptureKit
import Network
import CoreMedia
import AppKit
import os

enum CaptureMode: String {
    case mirror   // main display (Milestone 1)
    case extend   // virtual display (Milestone 2)
}

/// How the sender reaches the receiver. Reconnects re-dial from scratch, so
/// a USB device that was replugged (new usbmuxd DeviceID) is found again.
enum SenderTransport {
    case tcp(NWEndpoint)                   // WiFi (Bonjour) or -host/-port override
    case usb(udid: String?, port: UInt16)  // native usbmuxd dial; nil = first device
    case accessory(serial: String)         // Android over USB in accessory mode (AOA)
}

@available(macOS 14.0, *)
final class MacSender: NSObject, SCStreamOutput, SCStreamDelegate {

    // Status surfaced to the UI (updated on main thread).
    @MainActor var onStatus: ((String) -> Void)?
    @MainActor var onStats: ((Int, Double) -> Void)?   // framesSent, mbps
    // Fired when a previously connected device stays gone past the grace
    // period — the controller ends the session (capture, virtual display,
    // recording indicator all torn down) instead of dialing forever or
    // silently coming back over a different transport.
    @MainActor var onDisconnected: (() -> Void)?
    // Fired when the receiver announces its device locked. The controller
    // ends this session — an invisible display strands the cursor — and
    // starts a fresh one that waits for the wake.
    @MainActor var onPeerSleeping: (() -> Void)?
    // Fired when the receiver announces the app is quitting: deliberate,
    // so the controller ends the session without arming a reconnect.
    @MainActor var onPeerClosed: (() -> Void)?
    // Fired once a TCP connection is live, with whether it runs over a
    // wired path (Thunderbolt Bridge / Ethernet) rather than WiFi — the UI
    // labels the row so the user can see the cable is actually in use.
    @MainActor var onTransportPath: ((_ wired: Bool) -> Void)?
    // Fired on every hello — carries the receiver's install id so the
    // controller can deduplicate USB/WiFi sessions to the same device.
    @MainActor var onHello: ((PhoneInfo) -> Void)?
    // Fired when the receiver reports its brightness (`brightness` message).
    @MainActor var onBrightness: ((Double) -> Void)?
    // Fired when the user stopped the capture from the system UI (menu-bar
    // recording indicator / "Stop Extending"). The controller disconnects
    // the session — teardown plus auto-connect opt-out — so the app honors
    // the stop instead of fighting it.
    @MainActor var onCaptureStoppedByUser: (() -> Void)?
    // Fired when the device's display identity had to be abandoned (macOS
    // saved hostile state for it — see setupExtend) and a bumped identity
    // came online instead: carries the validated TOTAL offset from the
    // device's base identity, for the controller to store as-is. Absolute,
    // not a delta — repeated bumps in one session must not accumulate into
    // an offset nothing ever validated.
    @MainActor var onDisplayIdentityBumped: ((UInt32) -> Void)?

    private var stream: SCStream?
    // Never reconfigured, only replaced: capture and the timers read it on
    // `queue` while setup, reconfigure and stop() swap it from other threads.
    // It may be read with `pipelineLock` held, never the other way around.
    private let encoderReference = VideoEncoder.Reference()
    private var encoder: VideoEncoder? { encoderReference.current }
    // ProRes path (Shared/ProResStream.swift): while set, frames go to it
    // instead of `encoder`, which stays alive as the fallback.
    // Guarded by its own lock: the busy check reads it under `pipelineLock`.
    private let proresLock = NSLock()
    private var proresEncoderStorage: ProResEncoder?
    /// Set on the first ProRes failure; ProRes is not tried again this session.
    private var proresDisabled = false
    /// Whether the live virtual display was created at the everyday 110 Hz
    /// cap. ProRes never runs on an uncapped extended display.
    private var proresDisplayCapped = false
    /// `transport` is `.usb`, readable off `queue` (it is written there).
    private var transportIsCable = false
    /// "Extending to iPad (2420×1668" for the status line, which then gets
    /// " · ProRes)" or ")" as the codec in use changes.
    private var streamStatusBase = ""
    private var activeProRes: ProResEncoder? {
        proresLock.lock(); defer { proresLock.unlock() }
        return proresEncoderStorage
    }
    private var connection: NWConnection?
    private var virtualDisplay: VirtualDisplay? {
        didSet { publishedDisplayID.withLock { $0 = virtualDisplay?.displayID ?? 0 } }
    }
    // `virtualDisplay`'s id for the brightness keys, which ask from the main
    // thread while the sender assigns the display on its own queues.
    private let publishedDisplayID = OSAllocatedUnfairLock<CGDirectDisplayID>(initialState: 0)
    // Mac sound for this session (Mac/AudioForwarder.swift); on `queue`.
    private var audioForwarder: AudioForwarder?
    private let queue = DispatchQueue(label: "sender.video")

    // The dial target. Written on `queue` only (after init): the controller
    // can migrate a live session between transports via switchTransport.
    private var transport: SenderTransport
    private let endpointName: String
    private let mode: CaptureMode
    private let quality: StreamQuality
    // Stable per-device serial for the virtual display, so macOS can tell
    // multiple OpenDisplay monitors apart and persist their arrangement.
    private let displaySerial: UInt32
    // How far this device's identity has already moved off its base serial
    // and productID (identities macOS saved hostile state for are abandoned
    // permanently — see setupExtend). Advanced in-session when a fallback
    // identity is validated, so a rotation rebuild doesn't re-probe the
    // poisoned one.
    private var baseIdentityOffset: UInt32

    // ── Encoder parallelism limiter ─────────────────────────────────────────
    //
    // VTCompressionSessionEncodeFrame returns immediately; the hardware H.264
    // encoder runs asynchronously. If ScreenCaptureKit delivers the next frame
    // before the previous encode callback fires, VideoToolbox will run multiple
    // encodes in parallel inside the same session.
    //
    // Capping the encodes in flight at 1 enforces "latest frame wins" on the encoder:
    // skip captures while an encode is in flight (enc drops), then feed the next
    // fresh buffer when the callback clears the slot. The reference chain stays
    // valid (pre-encode skip → normal P-frame n→n+2); we do NOT force keyframes
    // on enc drops. Same for both codecs: measured on an M5 Pro, a second slot
    // buys frames only below 5K and roughly doubles p95 latency, at 5K it buys
    // none (research/hevc-m5-2026-09-29).
    //
    // The encoder keeps the count and enforces the limit it was created with.
    // Backpressure reads that limit (`VideoEncoder.maxInFlight`), never
    // `maxPendingEncodes` again, so the two cannot diverge once the limit is
    // chosen per stream. A frame stays in flight until `queue` has handed it
    // to the socket.
    private var encoderIsBusy: Bool {
        if let prores = activeProRes { return prores.inFlight >= prores.maxInFlight }
        guard let encoder else { return false }
        return encoder.inFlight >= encoder.maxInFlight
    }
    /// The limit the next encoder is created with: three, at any rate. One
    /// slot cannot keep up on the M4 Pro this was tuned on: a 2420x1668 HEVC
    /// frame spent 9-20 ms from capture to socket (it drifts between runs).
    /// Measured with the moving test pattern (tools/hz120/results):
    /// - 120 fps over USB: one slot with low-latency rate control 44.5 fps,
    ///   three slots without it 106.
    /// - 60 fps over Wi-Fi: one slot with low-latency 34 fps, three without 60.
    private func maxPendingEncodes(for configuration: VideoStreamConfiguration) -> Int {
        let override = UserDefaults.standard.integer(forKey: "maxPendingEncodes")
        if override > 0 { return override }   // A/B knob: -maxPendingEncodes N
        return 3
    }

    // ── Outstanding send backpressure (maxPendingSends = 3) ──────────────────
    //
    // pendingSends counts video frames whose NWConnection.send completion has
    // not fired yet — i.e. bytes still in flight / waiting on TCP ACKs. Allow a
    // small pipeline (3) so the link is not idle between ACKs; unlike the encoder,
    // a few outstanding sends helps throughput without piling up seconds of lag.
    //
    // When pendingSends hits the cap we skip the capture before encode (net
    // drops). Same drop point as enc drops, but means “TCP send queue full”, not
    // “encoder busy” — split counters (enc↓ vs net↓) so the HUD shows which
    // bottleneck fired. Never encode-then-discard: dropping here avoids wasting
    // VT work on frames that would only add latency.
    private var pendingSends = 0
    private let maxPendingSends = 3
    private let pipelineLock = NSLock()
    private var dropsEncThisWindow = 0
    private var dropsNetThisWindow = 0
    /// Largest coded frame sent since the last stats line, in bytes. Logged
    /// against the raw frame size: the hardware encoder kernel-panicked the
    /// Mac when frames neared raw size (VideoEncoder.maximumBitrate), and a
    /// per-frame cap is to be set from what normal use really produces.
    private var largestFrameThisWindow = 0
    private var dropsEncTotal = 0
    private var dropsNetTotal = 0
    private var needsKeyframe = true
    private var connectionReady = false
    // Queue-confined. A reconnect can land on a different receiver app at the
    // same address (e.g. an H.264-only release build): until this connection's
    // hello offers HEVC, an HEVC stream is neither announced nor sent to it.
    private var helloSeenOnConnection = false
    private var peerAcceptsActiveCodec: Bool {
        guard activeStreamConfigurationSnapshot?.codec == VideoStreamConfiguration.hevcCodec
        else { return true }
        return helloSeenOnConnection && lastHello?.videoCaps?.contains(where: {
            $0.codec.lowercased() == VideoStreamConfiguration.hevcCodec }) == true
    }
    private var stopped = false
    // The liveness monitors are self-rescheduling chains guarded only by
    // `stopped`; arm them at most once per instance so a double start() can't
    // stack parallel loops (the failure mode behind #75). Mirrors the
    // `monitorsStarted` guard the iOS PhoneReceiver already uses.
    private var monitorsStarted = false

    // Disconnect detection: before the first connection we dial patiently
    // (the user may start the Mac side first); once connected, a device that
    // stays gone past the grace ends the session via onDisconnected.
    private var everConnected = false
    private var disconnectedSince: Date?
    // A redial over accessory mode resets the device, waits for it twice and
    // relaunches the app: 5-7 s on a Pixel, so it gets more room.
    private var disconnectGraceSeconds: TimeInterval {
        if case .accessory = transport { 20 } else { 10 }
    }

    private var lastHello: PhoneInfo?
    private var helloContinuation: CheckedContinuation<PhoneInfo, Error>?
    private var inputInjector: InputInjector?

    // Liveness: both sides ping every 2s; if nothing arrives for 5s the link
    // is half-open (e.g. usbmuxd accepted but the device is gone) — reconnect.
    private var lastReceived = Date()

    // Session created after the receiver went to sleep: it refuses
    // connections until its screen is back, so dial failures mean "asleep",
    // not "app closed" — surface that instead of the usual hints. Cleared by
    // the first successful connection.
    private var awaitingWake: Bool

    // A capture that keeps dying is not coming back on its own (capture
    // authorization revoked, or saved display state blocks the identity) —
    // retrying forever spams WindowServer with create/destroy cycles and,
    // after a user-initiated stop, amounts to defying the user. Counted per
    // failed recovery round, reset by a capture that comes back up. On
    // `queue`.
    private var captureRecoveryFailures = 0
    private let maxCaptureRecoveryFailures = 5
    // Display sleep and screen lock make every recovery attempt fail until
    // the user is back, so rounds are deferred instead of spent on them —
    // otherwise any sleep longer than the budget ends the session. Set while
    // deferring so the wait logs once. On `queue`.
    private var waitingForConsole = false
    // The one pending recovery tick, cancelled and replaced on every arm so
    // a stream dying while a round is in flight can't leave two chains
    // running (both would fire on unlock and race `startCapture`, orphaning
    // an SCStream). A tick that finds a round in flight leaves re-arming to
    // that round. On `queue`.
    private var captureRecoveryWork: DispatchWorkItem?
    private var captureRecoveryInFlight = false

    // Consecutive actively-refused dials on a previously connected session.
    // Refusal is unambiguous: the device is reachable but nothing listens,
    // so the app was quit (a suspended app's kernel still accepts, and a
    // network blip times out instead of refusing). Three in a row (~3s)
    // ends the session early; the full 10s grace stays reserved for the
    // ambiguous failure kinds.
    private var consecutiveRefusals = 0
    private let refusalsBeforeGivingUp = 3
    private var dropsTotal: Int { dropsEncTotal + dropsNetTotal }

    // Local cursor echo: a cursor baked into the video carries the full
    // capture→encode→stream→display latency (~30ms perceived). Instead we
    // hide it from capture and stream its position on the control channel —
    // the phone draws it locally on the ~2ms path the touches use.
    // Escape hatch: `defaults write com.peetzweg.opensidecar.mac localCursor -bool false`.
    private let localCursor = UserDefaults.standard.object(forKey: "localCursor") == nil
        || UserDefaults.standard.bool(forKey: "localCursor")
    /// Touch mode's pointer handoff hides the pointer on the receiver and gives
    /// it back from the cursor-echo poll, so it needs the echo.
    private var pointerHandoff: PointerHandoff? { localCursor ? .shared : nil }
    // Cursor sampling must not share ScreenCaptureKit's serial callback queue:
    // a 4K encode submission can otherwise delay the next poll long before the
    // dedicated UDP channel gets a chance to help. Sampling lives here; only
    // confirmed UDP positions leave directly from this queue, independent of
    // capture, encoding, and TCP video delivery.
    private let cursorQueue = DispatchQueue(label: "sender.cursor", qos: .userInteractive)
    private var cursorTimer: DispatchSourceTimer?
    private var cursorImageTimer: DispatchSourceTimer?
    // Cable upgrade (PROTOCOL.md 6.4): while a WiFi session runs, probe the
    // receiver's advertised addresses over non-WiFi paths and migrate the
    // session the moment one answers — the Mac-to-Mac analogue of the
    // iPhone's WiFi→USB transport switch. All confined to `queue`.
    private var upgradeTimer: DispatchSourceTimer?
    private var upgradeProbes: [NWConnection] = []
    private var probeRoundGeneration = 0
    private var lastLoggedCandidates: [String] = []
    private var probeOutcomes: [String] = []
    private var lastLoggedProbeOutcomes: [String] = []
    private var peerAddrs: [String] = []
    // The Mac-to-Mac USB link takes ~25-30s to negotiate, and either side
    // can finish last. Peer-side lateness arrives as a re-hello; this
    // monitor catches OUR side coming up, so a probe fires the moment the
    // local interface is routable instead of up to 10s later.
    private var wiredPathMonitor: NWPathMonitor?
    // Probing is gated on this, not on wired-ness: the upgrade exists to get
    // OFF WiFi, and any non-WiFi path (bridge, USB-C link, even loopback)
    // is already as good as a probe could find — re-probing there would
    // migrate in a circle.
    private var currentPathUsesWiFi = false
    // Set while the live session rides the direct cable link (USB-C /
    // Thunderbolt host-to-host to a Mac receiver, link-local addressed).
    // Losing that link is treated as intent — see linkDied(). A merely-
    // wired path (a docked Mac on Ethernet streaming to a phone on WiFi)
    // must NOT count: silence there is a backgrounded receiver or the
    // phone's radio, and undocking should fall back to WiFi like it always
    // has. Computed by refreshDirectLinkClassification, cleared the moment
    // the session decides to redial (scheduleReconnect/switchTransport):
    // dial-phase failures take the grace/refusal rules, never this exit.
    private var currentPathDirectLink = false
    private var lastCursorSent: (x: Double, y: Double, visible: Bool) = (-1, -1, false)
    private var lastCursorPNGHash = 0
    // Cursor side channel (UDP, WiFi only): positions queue behind video
    // frames on the shared TCP socket and stutter under head-of-line
    // blocking. Opened when hello advertises cursorPort; while ready,
    // pollCursorPosition sends there instead. Sprites stay on TCP (up to
    // 24 KB, must arrive intact). Network state lives on `queue`; position
    // sampling, sequencing, and `lastCursorSent` live on `cursorQueue`.
    // The lock only publishes UDP readiness across those two queues.
    private let cursorNetworkLock = NSLock()
    private var cursorConnection: NWConnection?
    private var cursorChannelPort: NWEndpoint.Port?
    // Connection generation that negotiated `cursorConnection`. Protected by
    // `cursorNetworkLock` with the socket so an old cursorQueue sample cannot
    // resume after reconnect and adopt the new session's UDP flow.
    private var cursorConnectionGeneration: UInt64 = 0
    // True once the receiver acked a datagram (cursorAck). Until then every
    // position also rides TCP: UDP .ready proves only a local route, and a
    // silently firewalled port must not eat the cursor. Duplicates are
    // harmless — both paths carry the same sequence and the receiver drops
    // whatever is not newer.
    private var cursorChannelConfirmed = false
    private var cursorConnectionReady = false
    private var cursorSeq: UInt64 = 0
    // The TCP fallback crosses from `cursorQueue` to the sender `queue`.
    // Carry the session that owned the sample so a position queued just before
    // reconnect cannot adopt the fresh socket with its old, high sequence.
    // Only touched on `cursorQueue`.
    private var cursorSessionGeneration: UInt64 = 0
    private var captureDisplayID: CGDirectDisplayID = 0
    /// The receiver's panel is Display P3 (hello `gamut`): the virtual
    /// display, the capture and the stream are P3 (set from the hello).
    private var streamIsP3 = false
    /// Only touched on `queue` (the SCK sample queue).
    private var captureSourceCheck = CaptureSourceCheck()
    /// #391 re-attaches this session. If a fresh stream is misbound too,
    /// restarting forever is worse than a wrong picture: stop checking.
    private var wrongDisplayReattaches = 0
    private let maxWrongDisplayReattaches = 3
    // ScreenCaptureKit and VideoToolbox finish work asynchronously. During a
    // rotation, an old capture callback or a late encoder completion must not
    // put a frame from the retired display onto this device's new socket.
    // Bumped by whichever thread retires a capture and read on `queue` (the SCK
    // sample queue, where encoder completions run too), so it lives under
    // `pipelineLock` like the other pipeline state: read it via
    // `captureGenerationNow`.
    private var captureGeneration: UInt64 = 0
    private var captureGenerationNow: UInt64 {
        pipelineLock.lock()
        defer { pipelineLock.unlock() }
        return captureGeneration
    }

    // Input latency: touches arrive stamped in our clock (the phone applies
    // its sync offset); delta to now = network + deframe + dispatch.
    private var inputLatencies: [Double] = []
    // These policies bound noisy paths while retaining an explicit record when
    // details were suppressed. Unknown types and unparseable messages live on
    // `queue` with the rest of the control-connection state; encoder failures
    // are throttled the same way inside `VideoEncoder`.
    private var unknownTypeLogPolicy = UnknownControlTypeLogPolicy()
    // A framing desync feeds this garbage at the peer's message rate until the
    // watchdog redials, so it needs the same treatment. Detail is the byte
    // count of the last message that would not parse.
    private var unparseableControlLogPolicy = ThrottledLogPolicy<Int>()
    // Capture cadence: SCK only emits on content change, so the phone can't
    // tell "Mac rendered 45fps" from "frames got lost" — count deliveries here.
    private var capFrames = 0
    private var capWindowStart = Date()
    // Selection and pacing cross the async capture setup task and the serial
    // SCK queue, where encoder completions run too. Keep both under
    // pipelineLock so a reconfiguration cannot race a frame admission or
    // announcement.
    private var activeStreamConfiguration: VideoStreamConfiguration?
    private var frameRateLimiter = FrameRateLimiter(framesPerSecond: 60)

    private var framesSent = 0
    private var bytesSent = 0
    private var statsWindowStart = Date()

    // ScreenCaptureKit emits frames only when content changes. After a
    // reconnect on a static screen there is nothing to hang the forced
    // keyframe on — so keep the last frame around and re-encode it.
    private var lastPixelBuffer: CVPixelBuffer?
    private var lastCaptureAt = Date.distantPast
    /// Debounced replay after encoder/send backpressure drops a frame.
    /// At most one timer is active; each new drop resets the 30ms deadline.
    private var dropReplayTimer: DispatchSourceTimer?
    #if DEBUG
    /// Settle refinement (#322 step 2, Debug-only experiment): once capture has been
    /// quiet for `refineIdleMs`, re-encode `lastPixelBuffer` for
    /// `refineFrames` frames at `refineBoost` x the base bitrate. One timer,
    /// cancelled and replaced by every changed capture frame.
    private let refineFrames = UserDefaults.standard.integer(forKey: "refineFrames")
    private let refineBoost = UserDefaults.standard.object(forKey: "refineBoost") == nil
        ? 4.0 : UserDefaults.standard.double(forKey: "refineBoost")
    private let refineIdleMs = UserDefaults.standard.object(forKey: "refineIdleMs") == nil
        ? 150 : UserDefaults.standard.integer(forKey: "refineIdleMs")
    private var refineTimer: DispatchSourceTimer?
    private var refineRemaining = 0
    #endif
    /// Bitrate the encoder was configured with; refinement restores it.
    private var baseBitrate = 0

    init(transport: SenderTransport, name: String, mode: CaptureMode,
         quality: StreamQuality = .best, displaySerial: UInt32 = 0x0001,
         identityOffset: UInt32 = 0, awaitingWake: Bool = false) {
        self.transport = transport
        if case .usb = transport { transportIsCable = true }
        self.endpointName = name
        self.mode = mode
        self.quality = quality
        self.displaySerial = displaySerial
        self.baseIdentityOffset = identityOffset
        self.awaitingWake = awaitingWake
        super.init()
    }

    // MARK: - Lifecycle

    func start() async throws {
        stopped = false
        queue.async { self.connect() }   // dial state lives on `queue`
        if !monitorsStarted {
            monitorsStarted = true
            schedulePing()
            scheduleWatchdog()
        }

        // Screen Recording permission: poll until granted. No auto-prompt at
        // launch — the permission panel's Grant button triggers the system
        // dialog, so the request always has visible context.
        if !CGPreflightScreenCaptureAccess() {
            await status("Screen Recording permission needed — see Permissions below")
            Log.info("Screen Recording permission missing — waiting for grant via the permission panel")
            while !CGPreflightScreenCaptureAccess() {
                try await Task.sleep(for: .seconds(2))
                if stopped { return }
            }
            Log.info("Screen Recording permission granted")
        }

        switch mode {
        case .mirror:
            // Mirror also waits for hello so receiver capabilities are applied
            // before the first encoder is created. Legacy receivers omit the
            // new fields and retain the existing H.264 behavior.
            let info = try await waitForHello()
            let content = try await SCShareableContent.current
            guard let display = content.displays.first else {
                throw NSError(domain: "MacSender", code: 1,
                              userInfo: [NSLocalizedDescriptionKey: "no displays found"])
            }
            // SCDisplay.width/height are POINTS. Capturing at points on a
            // Retina panel discards half the raster before the encoder ever
            // sees it, and no quality setting can bring it back — read the
            // true pixel size from the active display mode.
            let displayMode = CGDisplayCopyDisplayMode(display.displayID)
            let pixelsW = displayMode?.pixelWidth ?? display.width
            let pixelsH = displayMode?.pixelHeight ?? display.height
            try await startCapture(display: display,
                                   sourcePixelsWide: pixelsW, sourcePixelsHigh: pixelsH,
                                   receiver: info)

        case .extend:
            // awaitingWake is queue-confined — read it there before surfacing.
            queue.async { [weak self] in
                guard let self else { return }
                let text = self.awaitingWake
                    ? "\(self.endpointName) is asleep — reconnects when it wakes…"
                    : "Waiting for the device to connect…"
                Task { await self.status(text) }
            }
            let info = try await waitForHello()
            try await setupExtend(info)
            // A hello during setup (a rotation inside the identity retry or
            // promotion window) found no stream to reconfigure; apply it now.
            // Same for a canvas rebuild requested before any stream existed
            // (a 2x refusal or an HEVC failure during setup).
            if let latest = lastHello,
               streamSelectionInputsChanged(from: info, to: latest) || canvasNeedsRebuild {
                canvasNeedsRebuild = false
                await reconfigure(latest)
            }

            // Touch back-channel (Milestone 3). Needs Accessibility trust;
            // streaming works without it, so don't interrupt with a prompt —
            // the permission panel's Grant button asks when the user is ready.
            if !AXIsProcessTrusted() {
                await status("Extending — grant Accessibility for touch input")
                // Event posting is trust-checked per-post, so it starts working
                // the moment the user grants — poll just to log/report it.
                while !AXIsProcessTrusted() {
                    try await Task.sleep(for: .seconds(2))
                    if stopped { return }
                }
                Log.info("Accessibility permission granted — touch input live")
            }
        }
    }

    /// Build (or rebuild) the virtual display + capture for the announced
    /// phone dimensions. Called at startup and again whenever the phone
    /// rotates (it re-sends hello with swapped dimensions).
    /// The desktop the sender decides for this receiver (`DesktopPolicy`).
    private func desktopPlan(for info: PhoneInfo) -> DesktopPlan {
        var plan = DesktopPolicy.plan(facts: info.facts, choice: displaySize(for: info))
        #if DEBUG
        // `-forceDesktopPoints 374x666` asks for a 2x desktop macOS refuses,
        // to exercise the 1x fallback (#292).
        if let forced = UserDefaults.standard.string(forKey: "forceDesktopPoints")?
            .split(separator: "x").compactMap({ Int($0) }), forced.count == 2 {
            plan = DesktopPlan(desktop: VirtualCanvasSize(pointsWide: forced[0], pointsHigh: forced[1]),
                               explicit: true, presentable: plan.presentable)
        }
        #endif
        if isRefused(plan.desktop) {
            plan = DesktopPolicy.oneXFallback(facts: info.facts)
        }
        return plan
    }

    /// The virtual display for the receiver: the plan's desktop, a default
    /// one capped at the stream size so capture is 1:1 (`DesktopPolicy.canvas`).
    /// Debug builds: `-canvasAtStreamSize NO` keeps the uncapped desktop for A/B tests.
    private func desktopCanvas(for info: PhoneInfo) -> VirtualCanvasSize {
        let plan = desktopPlan(for: info)
        #if DEBUG
        let defaults = UserDefaults.standard
        if defaults.object(forKey: "canvasAtStreamSize") != nil,
           !defaults.bool(forKey: "canvasAtStreamSize") { return plan.desktop }
        #endif
        let canvas = DesktopPolicy.canvas(
            for: plan,
            codec: preferredCodec(for: info, source: plan.desktopPixels),
            legacyCeiling: legacyEncodeCeiling(for: info),
            videoCaps: info.videoCaps,
            displayMaxFrameRate: info.displayMaxFrameRate)
        if isRefused(canvas) {
            return DesktopPolicy.oneXFallback(facts: info.facts).desktop
        }
        if canvas != plan.desktop {
            Log.info("canvas capped at the stream size: \(canvas.pointsWide)x\(canvas.pointsHigh)pt "
                + "@\(canvas.scale)x for a \(plan.desktop.pointsWide)x\(plan.desktop.pointsHigh)pt desktop")
        }
        return canvas
    }

    /// The user's per-device desktop size (the Display size control),
    /// read on every hello so a reconnect, a transport switch and a rotation
    /// all apply it.
    private func displaySize(for info: PhoneInfo) -> DisplaySize {
        DisplaySizeStore.load(key: displaySizeKey(for: info))
    }

    func displaySizeKey(for info: PhoneInfo) -> String {
        DisplaySizeStore.key(installID: info.id, serial: displaySerial)
    }

    /// Store a new choice and resize this session's display in place.
    func setDisplaySize(_ size: DisplaySize, for info: PhoneInfo) {
        let key = displaySizeKey(for: info)
        guard DisplaySizeStore.load(key: key) != size else { return }
        DisplaySizeStore.save(size, key: key)
        Log.info("display size set to \(size.rawValue) for \(key)")
        guard mode == .extend else { return }
        scheduleCanvasRebuild()
    }

    /// What every choice gives this receiver now (Best quality, so the
    /// caption describes the size, not the quality setting). Empty when
    /// mirroring: the desktop is this Mac's own display there.
    func displaySizeOutcomes(for info: PhoneInfo) -> [DisplaySizeOutcome] {
        guard mode == .extend else { return [] }
        return DisplaySize.allCases.map { choice in
            var plan = DesktopPolicy.plan(facts: info.facts, choice: choice)
            if isRefused(plan.desktop) {
                plan = DesktopPolicy.oneXFallback(facts: info.facts)
            }
            return DesktopPolicy.outcome(
                of: plan, choice: choice,
                codec: preferredCodec(for: info, source: plan.desktopPixels),
                legacyCeiling: legacyEncodeCeiling(for: info),
                videoCaps: info.videoCaps,
                displayMaxFrameRate: info.displayMaxFrameRate)
        }
    }

    /// 2x desktops macOS refused on this session's display (#292); the
    /// desktop policy runs the 1x fallback instead of any of them.
    /// Written from the display's enforcement loop, read from capture and
    /// control paths, so it lives under `pipelineLock`.
    private var refusedDesktopsStorage: Set<VirtualCanvasSize> = []

    private func isRefused(_ desktop: VirtualCanvasSize) -> Bool {
        pipelineLock.lock(); defer { pipelineLock.unlock() }
        return refusedDesktopsStorage.contains(desktop)
    }

    /// Runs on `queue`, where `lastHello` lives.
    private func modeRefused(_ refused: VirtualCanvasSize, info: PhoneInfo) {
        pipelineLock.lock()
        let inserted = refusedDesktopsStorage.insert(refused).inserted
        pipelineLock.unlock()
        guard inserted else { return }
        let fallback = DesktopPolicy.oneXFallback(facts: info.facts).desktop
        Log.info("macOS refused \(refused.pointsWide)x\(refused.pointsHigh) @2x, running "
            + "\(fallback.pointsWide)x\(fallback.pointsHigh) @1x")
        scheduleCanvasRebuild()
    }

    /// Log once per session that a receiver's `panel` failed validation.
    private var loggedInvalidPanel = false

    /// HEVC when the receiver offers it and this Mac can encode that stream
    /// in hardware (see `VideoStreamConfiguration.preferredCodec`). The encoder
    /// is probed at the real stream size before the canvas is sized, so a Mac
    /// that cannot encode it gets an H.264-sized desktop from the start. A
    /// failed HEVC encoder later switches this session to H.264.
    private func preferredCodec(for info: PhoneInfo, source: PixelSize) -> String {
        let codec = VideoStreamConfiguration.preferredCodec(
            receiverCapabilities: info.videoCaps,
            senderEncodesHEVC: Self.hardwareHEVCEncoder && !hevcEncoderFailed)
        guard codec == VideoStreamConfiguration.hevcCodec else { return codec }
        guard let best = try? VideoStreamConfiguration.make(
            source: source, quality: .best, codec: codec,
            receiverCapabilities: info.videoCaps,
            displayMaxFrameRate: info.displayMaxFrameRate,
            presentable: info.facts.pixels) else { return codec }
        if Self.canEncodeHEVC(best.encodedSize) { return codec }
        return VideoStreamConfiguration.h264Codec
    }

    /// Apple silicon only for now: Intel senders' HEVC encode speed is
    /// unmeasured, and H.264 is the known-good path there.
    private static let hardwareHEVCEncoder: Bool = {
        #if arch(arm64)
        let available = canEncodeHEVC(PixelSize(width: 1920, height: 1080))
        Log.info("hardware HEVC encoder: \(available ? "available" : "unavailable")")
        return available
        #else
        return false
        #endif
    }()
    private var hevcEncoderFailed: Bool {
        get { pipelineLock.lock(); defer { pipelineLock.unlock() }; return hevcEncoderFailedStorage }
        set { pipelineLock.lock(); hevcEncoderFailedStorage = newValue; pipelineLock.unlock() }
    }
    private var hevcEncoderFailedStorage = false

    /// A session can be created and then reject every frame, which leaves the
    /// receiver black. For HEVC that is recoverable: after a run of failures
    /// with no success, switch this sender to H.264 and rebuild the stream
    /// (canvas included) from the latest hello. On `queue`, from the encoder
    /// once `VideoEncoder.persistentFailureThreshold` frames in a row failed.
    private func handlePersistentFailure(of failing: VideoEncoder) {
        // A stream that has moved on to another encoder starts its own count.
        guard failing === encoder else { return }
        pipelineLock.lock()
        let giveUp = failing.configuration.codec == VideoStreamConfiguration.hevcCodec
            && !hevcEncoderFailedStorage
        if giveUp { hevcEncoderFailedStorage = true }
        pipelineLock.unlock()
        guard giveUp else { return }
        Log.info("HEVC encoder failed \(VideoEncoder.persistentFailureThreshold) frames in a row; switching to H.264")
        guard let info = lastHello else { return }
        Task { await self.reconfigure(info) }
    }

    /// Throwaway hardware HEVC session at this size, cached per size.
    private static func canEncodeHEVC(_ size: PixelSize) -> Bool {
        #if DEBUG
        if UserDefaults.standard.bool(forKey: "failHEVCEncoder") { return false }
        #endif
        return VideoEncoder.canEncodeHEVC(size)
    }

    private func legacyEncodeCeiling(for info: PhoneInfo) -> PixelSize? {
        guard let maxW = info.maxEncodeWide, let maxH = info.maxEncodeHigh,
              maxW > 0, maxH > 0 else { return nil }
        return PixelSize(width: maxW, height: maxH)
    }

    private func setupExtend(_ info: PhoneInfo) async throws {
        let facts = info.facts
        Log.info("phone hello: " + (info.panel?.facts != nil
            ? "panel \(facts.pixelsWide)x\(facts.pixelsHigh) @\(facts.scale)"
                + (facts.pointsWide.map { " points \($0)x\(facts.pointsHigh ?? 0)" } ?? "")
            : "legacy \(info.pixelsWide)x\(info.pixelsHigh) @\(info.scale)x"))
        noteInvalidPanel(info)

        // The desktop comes from `DesktopPolicy` (2x HiDPI for Retina-like
        // panels, 1x otherwise). Large modes are applied only after a
        // conservative bootstrap mode is online; some saved macOS display
        // states reject the same mode when it is present at creation.
        let canvas = desktopCanvas(for: info)
        guard let canvasPlan = VirtualCanvasSizing.plan(
            pixelsWide: canvas.pixelsWide, pixelsHigh: canvas.pixelsHigh,
            scale: canvas.scale) else {
            throw NSError(domain: "MacSender", code: 7,
                          userInfo: [NSLocalizedDescriptionKey: "the receiver reported an invalid display size"])
        }
        let requestedCanvas = canvasPlan.requested
        let bootstrapCanvas = canvasPlan.bootstrap
        let pointsWide = bootstrapCanvas.pointsWide
        let pointsHigh = bootstrapCanvas.pointsHigh
        let receiverMM = info.panelMillimeters.flatMap {
            $0.count == 2 ? CGSize(width: $0[0], height: $0[1]) : nil
        }
        let mm = VirtualCanvasSizing.physicalSizeInMillimeters(for: canvas, receiverMillimeters: receiverMM)
        // A P3 display is OFF unless the dev knob `p3Display` is set. Measured
        // on an iPad Pro M5 (tools/hz120/colour, 2026-12-02): the iPad's video
        // layer treats an untagged stream as sRGB, so a P3 display made
        // everyday sRGB colours duller (sRGB red shown as 234,51,33), and a
        // P3-tagged stream was clipped to sRGB with midtones lifted. The
        // generic display with an untagged stream reproduces greys and sRGB
        // colours within 1 level. True P3 needs a P3 presentation path on the
        // iPad (e.g. a CAMetalLayer in Display P3), not just the Mac side.
        // Since 2026-12-02 the iPad's Metal renderer draws into a Display P3
        // layer and announces `p3Video`; only then is the display made P3.
        streamIsP3 = Self.wantsP3(info)
        Log.info("display identity: \(Int(mm.width))x\(Int(mm.height)) mm"
            + (receiverMM == nil || mm == receiverMM ? "" : " (receiver's own size not usable here)")
            + ", colour \(streamIsP3 ? "Display P3" : "default")")

        // USB sessions can start before lockdown resolves the device name —
        // fall back to the kind from the hello rather than the generic label.
        let displayName = endpointName.hasPrefix("iPhone / iPad")
            ? "OpenDisplay — \(info.kind)"
            : "OpenDisplay — \(endpointName)"
        // Keep one stable identity across rotations. Reconfiguration below
        // applies a new mode to the existing virtual monitor, so macOS keeps
        // its windows and arrangement attached to this physical device.
        let serial = displaySerial
        // Arrangement memory (#116): keyed on the device's install id so the
        // display returns to its spot across transports and orientations —
        // the serial-keyed memory macOS keeps starts from scratch whenever
        // the serial changes. Old receivers without an id fall back to the
        // session serial, which is at least orientation-stable.
        let arrangementKey = info.id ?? String(format: "serial-%08x", displaySerial)
        let sizeInPoints = CGSize(width: pointsWide, height: pointsHigh)
        // Creating a display whose serial is still registered fails — e.g. a
        // just-quit instance's display lingers in WindowServer for a moment
        // after the process dies. Retry through that window instead of
        // parking the session on "Failed" until a manual reconnect.
        //
        // macOS also keys SAVED display state on this identity, and that
        // state can be hostile: the system UI's "Stop Extending" records a
        // config under which the identity never comes online again —
        // creation "succeeds" but the display joins neither the active
        // display list nor shareable content (#206, #221). Unlike the saved
        // mirror-set (#100) and 1x-mode variants, no post-creation
        // enforcement can undo that, so an identity that never surfaces is
        // abandoned for a fresh serial. The controller persists the working
        // offset, so the device skips its poisoned identities from then on.
        var vd: VirtualDisplay?
        var display: SCDisplay?
        var identityError = NSError(domain: "MacSender", code: 2,
                                    userInfo: [NSLocalizedDescriptionKey: "CGVirtualDisplay creation failed"])
        // Only a created-but-never-surfaced display proves the identity is
        // poisoned. Creation refusing outright usually means a twin still
        // holds the serial (just-quit instance, parallel debug build) —
        // moving to a fallback identity is fine for THIS session, but the
        // move must not be persisted over a merely-transient condition.
        var sawPoisonedIdentity = false
        // The 110 Hz cap goes on the display only when ProRes can run on it
        // (same test as the stream's, in `startCapture`).
        let proresCap = proresPlan(for: info, logging: false) != nil
            ? ProResStream.everydayFramesPerSecond : nil
        identities: for probe in 0..<UInt32(3) {
            let totalOffset = baseIdentityOffset &+ probe
            // A lingering serial belongs to a just-quit twin of the CURRENT
            // identity; fresh fallback identities get a shorter window.
            var created: VirtualDisplay?
            for attempt in 0..<(probe == 0 ? 8 : 3) {
                if attempt > 0 { try await Task.sleep(for: .seconds(2)) }
                // A Disconnect during the retry window tore the session down. Bail
                // before creating/assigning the display: the serial the old display
                // held is likely free now, so a late attempt would *succeed* and
                // resurrect the very zombie this retry exists to avoid. (Mirrors the
                // `if stopped` checks in the permission-poll loops above.)
                if stopped { return }
                let make: @MainActor () -> VirtualDisplay? = {
                    guard !self.stopped else { return nil }
                    let restoreOrigin = DisplayArrangement.origin(for: sizeInPoints, device: arrangementKey)
                    // The productID moves with the serial: field data in #206
                    // suggests some macOS versions key the hostile state on
                    // the product, not the serial — bumping both escapes
                    // either keying.
                    return VirtualDisplay(name: displayName,
                                          pointsWide: pointsWide, pointsHigh: pointsHigh,
                                          scale: bootstrapCanvas.scale,
                                          refreshRate: VideoStreamConfiguration.displayRefreshRate(
                                              displayMaxFrameRate: info.displayMaxFrameRate,
                                              receiverCapabilities: info.videoCaps,
                                              rateCap: proresCap),
                                          colorP3: self.streamIsP3,
                                          descriptorMaxPixelsPerAxis: canvasPlan.descriptorMaxPixelsPerAxis,
                                          sizeInMillimeters: mm,
                                          serialNum: serial &+ totalOffset,
                                          productID: 0x4F53 &+ totalOffset,
                                          restoreOrigin: restoreOrigin,
                                          onOriginChange: { origin, currentSize in
                                              DisplayArrangement.save(origin: origin, size: currentSize,
                                                                      device: arrangementKey)
                                          })
                }
                created = await makeAvoidingUnitClash(make)
                if stopped { throw CancellationError() }
                if let created {
                    await MainActor.run {
                        created.onModeRefused = { [weak self] refused in
                            self?.queue.async {
                                guard let self, let info = self.lastHello else { return }
                                self.modeRefused(refused, info: info)
                            }
                        }
                    }
                    break
                }
                Log.info("virtual display creation failed (identity +\(totalOffset), attempt \(attempt + 1)) — retrying")
                await status("Preparing virtual display…")
            }
            guard let candidate = created else { continue }
            virtualDisplay = candidate
            proresLock.lock(); proresDisplayCapped = proresCap != nil; proresLock.unlock()
            do {
                display = try await findSCDisplay(id: candidate.displayID)
                try ensureActiveDisplay(candidate)
                vd = candidate
                if probe > 0, sawPoisonedIdentity {
                    Log.info("display identity +\(totalOffset) came online — the previous one is "
                        + "poisoned by saved system state; persisting the offset")
                    baseIdentityOffset = totalOffset   // rebuilds skip the dead probe
                    Task { @MainActor in self.onDisplayIdentityBumped?(totalOffset) }
                }
                break identities
            } catch {
                if error is CancellationError {
                    if virtualDisplay === candidate { virtualDisplay = nil }
                    throw error
                }
                virtualDisplay = nil   // release the dead display and its serial
                // No shareable displays at all is a permission-side failure —
                // a different identity cannot help there.
                if (error as NSError).domain == "MacSender", (error as NSError).code == 4 { throw error }
                identityError = error as NSError
                sawPoisonedIdentity = true
                if stopped { return }
                Log.info("virtual display (identity +\(totalOffset)) never came online — trying a fresh identity")
                await status("Display blocked by saved macOS state — trying a fresh identity…")
            }
        }
        guard let vd, let display else {
            if sawPoisonedIdentity {
                throw NSError(domain: "MacSender", code: 5, userInfo: [
                    NSLocalizedDescriptionKey: "saved display state in macOS is blocking "
                        + "OpenDisplay's displays — log out and back in (or restart the Mac), then reconnect"])
            }
            throw identityError
        }
        try ensureActiveDisplay(vd)
        var captureDisplay = display
        if requestedCanvas != bootstrapCanvas {
            let promoted = await resizeInPlace(vd, pointsWide: requestedCanvas.pointsWide,
                                               pointsHigh: requestedCanvas.pointsHigh,
                                               arrangementKey: arrangementKey)
            try ensureActiveDisplay(vd)
            if promoted {
                do {
                    captureDisplay = try await findSCDisplay(
                        id: vd.displayID, expectedSize: requestedCanvas.cgSize)
                    try ensureActiveDisplay(vd)
                    Log.info("virtual display \(vd.displayID) promoted from "
                        + "\(bootstrapCanvas.pixelsWide)x\(bootstrapCanvas.pixelsHigh) to "
                        + "\(requestedCanvas.pixelsWide)x\(requestedCanvas.pixelsHigh)")
                } catch {
                    try ensureActiveDisplay(vd)
                    if error is CancellationError { throw error }
                    Log.info("large virtual display mode did not come online (\(error)) — "
                        + "continuing with a \(bootstrapCanvas.pixelsWide)x\(bootstrapCanvas.pixelsHigh) desktop canvas")
                    let rolledBack = await resizeInPlace(vd, pointsWide: bootstrapCanvas.pointsWide,
                                                         pointsHigh: bootstrapCanvas.pointsHigh,
                                                         arrangementKey: arrangementKey)
                    try ensureActiveDisplay(vd)
                    guard rolledBack else { throw error }
                    captureDisplay = try await findSCDisplay(
                        id: vd.displayID, expectedSize: bootstrapCanvas.cgSize)
                    try ensureActiveDisplay(vd)
                }
            } else {
                Log.info("large virtual display mode was rejected — continuing with a "
                    + "\(bootstrapCanvas.pixelsWide)x\(bootstrapCanvas.pixelsHigh) desktop canvas")
            }
        }

        try ensureActiveDisplay(vd)
        inputInjector = InputInjector(displayID: vd.displayID, pointerHandoff: pointerHandoff)
        try await startCapture(display: captureDisplay,
                               sourcePixelsWide: vd.pixelsWide,
                               sourcePixelsHigh: vd.pixelsHigh,
                               receiver: info)
        try ensureActiveDisplay(vd)

        // Debug aid (`defaults write com.peetzweg.opensidecar.mac testPattern -bool true`):
        // an animated window on the virtual display generates a constant frame
        // stream so steady-state latency can be measured without user activity.
        if UserDefaults.standard.bool(forKey: "testPattern") {
            let id = vd.displayID
            Task { @MainActor in TestPattern.show(on: id) }
        }
        // Pencil-to-glass probe canvas (`-pencilProbe YES`), independent of testPattern.
        if UserDefaults.standard.bool(forKey: PencilProbe.defaultsKey) {
            let id = vd.displayID
            Task { @MainActor in PencilProbeCanvas.show(on: id) }
        }
    }

    /// Tear down and rebuild when the receiver changes dimensions or video
    /// constraints. Loops until the stream matches the latest hello, so a
    /// capability update that arrives mid-rebuild is not lost.
    private var reconfiguring = false
    /// The rebuild waiting out a burst of hellos; replaced by each new one.
    private var pendingReconfigure: Task<Void, Never>?
    private var lastSelectionChange: ContinuousClock.Instant?
    /// When the latest selection change may be built: 25 ms after a lone
    /// change, 150 ms after the last change of a burst. Confined to `queue`,
    /// like the two above.
    private var selectionSettlesAt = ContinuousClock.now

    /// A lone change (a fold, a single rotation) rebuilds almost at once:
    /// every millisecond here is a stale picture on the receiver. The 25 ms
    /// grace lets a change a receiver announces in several hellos sent back
    /// to back (a new refresh rate, then the new size) land as one rebuild.
    /// A burst (a quick double rotation, a live window resize) waits until
    /// it settles. `reconfigure` itself picks up hellos that land while it
    /// runs, under the same rule.
    private func scheduleReconfigure() {
        // Part of the change already waiting out its grace: that rebuild
        // reads the latest hello when it starts.
        guard let wait = noteSelectionChange() else { return }
        pendingReconfigure?.cancel()
        pendingReconfigure = Task {
            try? await Task.sleep(for: wait)
            guard !Task.isCancelled else { return }
            guard let current = self.lastHello else { return }
            // Its own task: cancelling the wait must never abort a rebuild
            // that already tore the old stream down.
            Task { await self.reconfigure(current) }
        }
    }

    /// Starts the settle clock for a selection change and returns its wait,
    /// or nil when the change is part of one still inside its grace. Hellos
    /// that land mid-rebuild, while no stream exists, only start the clock:
    /// `reconfigure` builds them after its pass, once they settle.
    private func noteSelectionChange() -> Duration? {
        let now = ContinuousClock.now
        if let last = lastSelectionChange, now - last < .milliseconds(25) { return nil }
        let isLoneChange = lastSelectionChange.map { now - $0 > .milliseconds(500) } ?? true
        let wait: Duration = isLoneChange ? .milliseconds(25) : .milliseconds(150)
        lastSelectionChange = now
        selectionSettlesAt = now + wait
        return wait
    }

    private func reconfigure(_ info: PhoneInfo) async {
        guard !reconfiguring, !stopped else { return }
        reconfiguring = true
        defer { reconfiguring = false }
        var target = info
        while !stopped {
            let facts = target.facts
            Log.info("reconfiguring stream for a \(facts.pixelsWide)x\(facts.pixelsHigh) panel")
            // A cached frame is valid for a network reconnect to the same
            // display, but never for a rotation: it belongs to the retired
            // desktop and can otherwise be replayed onto the new one.
            invalidateCapturePipeline(discardingLastFrame: true)
            if let stream { try? await stream.stopCapture() }
            stream = nil
            invalidateEncoder()
            needsKeyframe = true
            do {
                switch mode {
                case .mirror:
                    let content = try await SCShareableContent.current
                    guard let display = content.displays.first else {
                        throw NSError(domain: "MacSender", code: 1,
                                      userInfo: [NSLocalizedDescriptionKey: "no display found"])
                    }
                    let displayMode = CGDisplayCopyDisplayMode(display.displayID)
                    try await startCapture(
                        display: display,
                        sourcePixelsWide: displayMode?.pixelWidth ?? display.width,
                        sourcePixelsHigh: displayMode?.pixelHeight ?? display.height,
                        receiver: target)
                case .extend:
                    // A colour change needs a new display: its primaries are
                    // fixed at creation, so a resize would keep the old ones.
                    if Self.wantsP3(target) == streamIsP3,
                       try await resizeExistingDisplay(for: target) {
                        // The display identity survived, so WindowServer has no
                        // reason to migrate this device's windows to a sibling.
                    } else {
                        // Safety fallback for a system that refuses an in-place
                        // mode switch. This keeps the old recovery behaviour.
                        virtualDisplay = nil
                        try await setupExtend(target)
                    }
                }
            } catch {
                if error is CancellationError { return }
                Log.info("reconfigure failed: \(error)")
                await status("Stream reconfiguration failed: \(error.localizedDescription)")
                return
            }
            guard let pending = lastHello,
                  streamSelectionInputsChanged(from: target, to: pending) || canvasNeedsRebuild else { return }
            // A burst that outlasts a pass (a Stage Manager drag) settles
            // first, as in scheduleReconfigure: every pass rebuilds the
            // display and can rearrange the Mac's windows, so jumping to each
            // newest hello would rebuild at sizes the user only passes through.
            await waitForSelectionToSettle()
            guard let latest = lastHello,
                  streamSelectionInputsChanged(from: target, to: latest) || canvasNeedsRebuild else { return }
            canvasNeedsRebuild = false
            target = latest
        }
    }

    private func waitForSelectionToSettle() async {
        while !stopped {
            let settlesAt = await withCheckedContinuation { continuation in
                queue.async { continuation.resume(returning: self.selectionSettlesAt) }
            }
            guard settlesAt > .now else { return }
            do { try await Task.sleep(until: settlesAt, clock: .continuous) } catch { return }
        }
    }

    /// Set when the HEVC encoder failed after the canvas was sized for HEVC:
    /// the next reconfigure resizes it for H.264 so capture is 1:1 again.
    private var canvasNeedsRebuild = false
    private func scheduleCanvasRebuild() {
        canvasNeedsRebuild = true
        Task {
            try? await Task.sleep(for: .milliseconds(300))
            guard let info = self.lastHello, self.canvasNeedsRebuild else { return }
            // Still in setup: `start()` picks the flag up once setupExtend
            // returns, so a second capture path never starts beside it.
            guard self.stream != nil else { return }
            // A running reconfigure picks the flag up at the end of its pass.
            if !self.reconfiguring { self.canvasNeedsRebuild = false }
            await self.reconfigure(info)
        }
    }

    /// Make the display, capture and stream Display P3 for this receiver: a P3
    /// panel that presents P3 exactly (`p3Video`, the iPad's Metal renderer),
    /// or the dev knob `p3Display`. See the measurements in setupExtend.
    static func wantsP3(_ info: PhoneInfo) -> Bool {
        info.isP3 && (info.features?.contains(ReceiverFeature.p3Video) == true
                      || UserDefaults.standard.bool(forKey: "p3Display"))
    }

    private func streamSelectionInputsChanged(from old: PhoneInfo,
                                              to new: PhoneInfo) -> Bool {
        let receiverConstraintsChanged = old.maxEncodeWide != new.maxEncodeWide
            // The display's colour space is fixed when it is created.
            || Self.wantsP3(old) != Self.wantsP3(new)
            || old.maxEncodeHigh != new.maxEncodeHigh
            || old.displayMaxFrameRate != new.displayMaxFrameRate
            || old.videoCaps != new.videoCaps
            || old.facts.pixels != new.facts.pixels
        // The derived desktop, not the raw fields: a hello that changes
        // nothing the policy reads keeps the display as it is.
        let desktopChanged = mode == .extend
            && desktopPlan(for: old) != desktopPlan(for: new)
        return receiverConstraintsChanged || desktopChanged
    }

    /// Apply a rotated mode when needed and restart the capture/encoder pieces.
    /// The canvas follows the panel and the stream cap (`canvasPixels`), so a
    /// capability update that changes the cap also resizes the desktop.
    /// Returns false only when there is no reusable display or its previous
    /// canvas cannot be recovered, letting the caller rebuild as a last resort.
    private func resizeExistingDisplay(for info: PhoneInfo) async throws -> Bool {
        guard let vd = virtualDisplay else { return false }
        try ensureActiveDisplay(vd)

        let canvas = desktopCanvas(for: info)
        let scale = canvas.scale
        let pointsWide = canvas.pointsWide
        let pointsHigh = canvas.pointsHigh
        let arrangementKey = info.id ?? String(format: "serial-%08x", displaySerial)
        let size = CGSize(width: pointsWide, height: pointsHigh)
        let previous = VirtualCanvasSize(pointsWide: vd.pointsWide,
                                         pointsHigh: vd.pointsHigh,
                                         scale: vd.scale)
        let dimensionsChanged = vd.pointsWide != pointsWide || vd.pointsHigh != pointsHigh
            || vd.scale != scale
        let didResize = if dimensionsChanged {
            await resizeInPlace(vd, pointsWide: pointsWide, pointsHigh: pointsHigh, scale: scale,
                                arrangementKey: arrangementKey)
        } else {
            true
        }
        try ensureActiveDisplay(vd)
        guard didResize else {
            Log.info("virtual display mode \(canvas.pixelsWide)x\(canvas.pixelsHigh) was rejected — "
                + "resuming the existing \(previous.pixelsWide)x\(previous.pixelsHigh) desktop canvas")
            return try await resumeExistingCanvas(vd, canvas: previous,
                                                  receiver: info)
        }

        let display: SCDisplay
        do {
            display = try await findSCDisplay(id: vd.displayID, expectedSize: size)
            try ensureActiveDisplay(vd)
        } catch {
            try ensureActiveDisplay(vd)
            if error is CancellationError { throw error }
            let nsError = error as NSError
            guard dimensionsChanged,
                  !(nsError.domain == "MacSender" && nsError.code == 4) else { throw error }
            Log.info("virtual display mode \(canvas.pixelsWide)x\(canvas.pixelsHigh) did not come online "
                + "(\(error)) — rolling back to \(previous.pixelsWide)x\(previous.pixelsHigh)")
            let rolledBack = await resizeInPlace(vd, pointsWide: previous.pointsWide,
                                                 pointsHigh: previous.pointsHigh,
                                                 scale: previous.scale,
                                                 arrangementKey: arrangementKey)
            try ensureActiveDisplay(vd)
            guard rolledBack else { return false }
            return try await resumeExistingCanvas(vd, canvas: previous,
                                                  receiver: info)
        }
        try ensureActiveDisplay(vd)
        try await startCapture(display: display,
                               sourcePixelsWide: pointsWide * scale,
                               sourcePixelsHigh: pointsHigh * scale,
                               receiver: info)
        try ensureActiveDisplay(vd)
        if dimensionsChanged {
            inputInjector = InputInjector(displayID: vd.displayID, pointerHandoff: pointerHandoff)
        }

        if dimensionsChanged, UserDefaults.standard.bool(forKey: "testPattern") {
            let id = vd.displayID
            Task { @MainActor in TestPattern.show(on: id) }
        }
        if dimensionsChanged, UserDefaults.standard.bool(forKey: PencilProbe.defaultsKey) {
            let id = vd.displayID
            Task { @MainActor in PencilProbeCanvas.show(on: id) }
        }
        return true
    }

    /// Resume capture on the last known-good mode without replacing the
    /// virtual monitor. Returning false tells the caller that this identity
    /// really is unavailable and a rebuild is the remaining recovery path.
    private func noteInvalidPanel(_ info: PhoneInfo) {
        guard info.hasInvalidPanel, !loggedInvalidPanel else { return }
        loggedInvalidPanel = true
        Log.info("receiver sent an invalid hello.panel (\(String(describing: info.panel))); "
            + "using the legacy \(info.pixelsWide)x\(info.pixelsHigh) fields")
    }

    private func resumeExistingCanvas(_ vd: VirtualDisplay, canvas: VirtualCanvasSize,
                                      receiver info: PhoneInfo) async throws -> Bool {
        do {
            try ensureActiveDisplay(vd)
            let display = try await findSCDisplay(id: vd.displayID,
                                                  expectedSize: canvas.cgSize)
            try ensureActiveDisplay(vd)
            try await startCapture(display: display,
                                   sourcePixelsWide: canvas.pixelsWide,
                                   sourcePixelsHigh: canvas.pixelsHigh,
                                   receiver: info)
            try ensureActiveDisplay(vd)
            inputInjector = InputInjector(displayID: vd.displayID, pointerHandoff: pointerHandoff)
            return true
        } catch {
            try ensureActiveDisplay(vd)
            if error is CancellationError { throw error }
            let nsError = error as NSError
            if nsError.domain == "MacSender", nsError.code == 4 { throw error }
            Log.info("existing virtual display \(vd.displayID) could not resume at "
                + "\(canvas.pixelsWide)x\(canvas.pixelsHigh) (\(error))")
            return false
        }
    }

    /// Apply a new mode to this session's display, unless the session has
    /// stopped or moved on to another display.
    @MainActor
    private func resizeInPlace(_ vd: VirtualDisplay, pointsWide: Int, pointsHigh: Int,
                               scale: Int? = nil, arrangementKey: String) async -> Bool {
        guard !stopped, virtualDisplay === vd else { return false }
        let origin = DisplayArrangement.origin(for: CGSize(width: pointsWide, height: pointsHigh),
                                               device: arrangementKey, resizing: vd.displayID)
        return await vd.resize(pointsWide: pointsWide, pointsHigh: pointsHigh, scale: scale,
                               movingTo: origin,
                               stillCurrent: { !self.stopped && self.virtualDisplay === vd })
    }

    private func ensureActiveDisplay(_ display: VirtualDisplay) throws {
        try Task.checkCancellation()
        guard !stopped, virtualDisplay === display else { throw CancellationError() }
    }

    /// Every live sender, so a unit clash can renumber its neighbours (#391).
    /// Main actor only.
    @MainActor private static let live = NSHashTable<MacSender>.weakObjects()

    /// Set while this sender's display is released so a sibling can take a
    /// clash-free unit number; capture recovery stays off until it is rebuilt.
    private var releasedForRenumbering = false

    /// Create a display with `make`, keeping unit numbers unique (#391).
    ///
    /// macOS numbers displays by count, so a display rebuilt while a later
    /// one survives lands on the survivor's number, and the two get crossed.
    /// Renumber in creation order instead: release the new display and every
    /// sibling display at or above the clashing number, recreate this one
    /// first, then let the siblings rebuild after it. A sibling's rebuild
    /// also replaces the display the clash damaged. This must hold the only
    /// reference to the display: a rebuild reuses the serial, which fails
    /// while the old object lives.
    @MainActor
    private func makeAvoidingUnitClash(_ make: @MainActor () -> VirtualDisplay?) async -> VirtualDisplay? {
        Self.live.add(self)
        var current: VirtualDisplay? = make()
        guard let id = current?.displayID, let clash = await DisplayUnits.clash(for: id) else { return current }
        let held = Self.live.allObjects
            .filter { $0 !== self && !$0.stopped && $0.mode == .extend }
            .compactMap { sender -> (sender: MacSender, unit: UInt32, display: CGDirectDisplayID)? in
                guard let displayID = sender.virtualDisplay?.displayID else { return nil }
                let unit = CGDisplayUnitNumber(displayID)
                return unit != UInt32.max && unit >= clash.unit ? (sender, unit, displayID) : nil
            }
            .sorted { $0.unit < $1.unit }
        // Only our own displays can be renumbered. A clash with anything
        // else (a real monitor, a display a stopped session left behind
        // while asleep) would re-clash on every rebuild and ping-pong.
        guard held.contains(where: { $0.display == clash.other }) else {
            Log.info("virtual display \(id) came up on unit \(clash.unit), already held by display "
                + "\(clash.other), which no live session owns — leaving it (#391)")
            return current
        }
        let siblings = held.map(\.sender)
        Log.info("virtual display \(id) came up on unit \(clash.unit), already held by display \(clash.other) — "
            + "renumbering \(siblings.count + 1) display(s) in creation order (#391)")
        current = nil
        var released = [id]
        for sibling in siblings {
            if let displayID = await sibling.releaseDisplayForRenumbering() { released.append(displayID) }
        }
        await DisplayUnits.waitUntilOffline(released)
        // The siblings are rebuilt whatever happens to this session from
        // here: one stopped mid-renumber must not strand them displayless.
        // One at a time, in their old order, each after this display is up.
        defer {
            Task { @MainActor in
                for sibling in siblings { await sibling.rebuildDisplayAfterRenumbering() }
            }
        }
        guard !stopped else { return nil }
        current = make()
        if let id = current?.displayID, let clash = await DisplayUnits.clash(for: id) {
            Log.info("virtual display \(id) still shares unit \(clash.unit) with display \(clash.other) after renumbering")
        }
        return current
    }

    /// Release this session's display so a sibling can renumber (#391).
    /// Returns the released display's id.
    @MainActor
    private func releaseDisplayForRenumbering() async -> CGDirectDisplayID? {
        // A recovery round or reconfigure in flight holds the display and
        // would race the rebuild with its own setupExtend: let it finish.
        for _ in 0..<50 where captureRecoveryInFlight || reconfiguring {
            try? await Task.sleep(for: .milliseconds(100))
        }
        guard !stopped, !releasedForRenumbering, let displayID = virtualDisplay?.displayID else { return nil }
        releasedForRenumbering = true
        invalidateCapturePipeline(discardingLastFrame: true)
        let retired = stream
        stream = nil
        try? await retired?.stopCapture()
        virtualDisplay = nil
        return displayID
    }

    @MainActor
    private func rebuildDisplayAfterRenumbering() async {
        guard releasedForRenumbering else { return }
        // Cleared on entry: a second renumbering caller must not start a
        // second setupExtend on the same session.
        releasedForRenumbering = false
        guard !stopped, let info = lastHello else { return }
        Log.info("rebuilding display after renumbering (#391)")
        do {
            try await setupExtend(info)
        } catch {
            Log.info("rebuild after renumbering failed (\(error)) — falling back to capture recovery")
            scheduleCaptureRecovery()
        }
    }

    /// The virtual display takes a moment to show up in shareable content.
    private func findSCDisplay(id: CGDirectDisplayID, expectedSize: CGSize? = nil) async throws -> SCDisplay {
        var lastDisplayCount = 0
        for _ in 0..<20 {
            try Task.checkCancellation()
            guard !stopped else { throw CancellationError() }
            let content = try await SCShareableContent.current
            try Task.checkCancellation()
            guard !stopped else { throw CancellationError() }
            lastDisplayCount = content.displays.count
            if let display = content.displays.first(where: {
                $0.displayID == id
                    && (expectedSize == nil
                        || ($0.width == Int(expectedSize!.width)
                            && $0.height == Int(expectedSize!.height)))
            }) {
                return display
            }
            try await Task.sleep(for: .milliseconds(250))
        }
        // An empty display list is a different disease from "ours is
        // missing": capture authorization is broken app-wide, and callers
        // must not burn fallback identities on it.
        if lastDisplayCount == 0 {
            throw NSError(domain: "MacSender", code: 4,
                          userInfo: [NSLocalizedDescriptionKey: "macOS returned no capturable displays — "
                              + "the screen may be locked; if this persists unlocked, re-grant "
                              + "Screen Recording in System Settings and relaunch"])
        }
        throw NSError(domain: "MacSender", code: 3,
                      userInfo: [NSLocalizedDescriptionKey: "virtual display never appeared in SCShareableContent"])
    }

    private func startCapture(display: SCDisplay,
                              sourcePixelsWide: Int, sourcePixelsHigh: Int,
                              receiver info: PhoneInfo) async throws {
        try Task.checkCancellation()
        guard !stopped else { throw CancellationError() }
        let legacyCeiling = legacyEncodeCeiling(for: info)
        let source = PixelSize(width: sourcePixelsWide, height: sourcePixelsHigh)
        // Every stream is bounded by the receiver's physical panel. Extend
        // captures our own virtual display, whose canvas may be capped below
        // the desktop; presets keep scaling from the desktop as the receiver
        // presents it (#322).
        let presentable = info.facts.pixels
        // ProRes runs only with the 110 fps cap on the stream and, when we
        // made the display, on the display too.
        var plan = proresPlan(for: info, logging: true)
        if plan != nil, mode == .extend {
            proresLock.lock(); let capped = proresDisplayCapped; proresLock.unlock()
            if !capped {
                Log.info("prores: session started off the cable; low-latency Pencil from the next connection")
                plan = nil
            }
        }
        let rateCap = plan != nil ? ProResStream.everydayFramesPerSecond : nil
        if rateCap != nil {
            Log.info("prores: everyday mode, stream and display capped at \(ProResStream.everydayFramesPerSecond) fps")
        }
        func select(_ codec: String) throws -> VideoStreamConfiguration {
            mode == .extend
                ? try VideoStreamConfiguration.makeForCanvas(
                    source,
                    panel: desktopPlan(for: info).streamReference,
                    quality: quality,
                    codec: codec,
                    legacyCeiling: legacyCeiling,
                    receiverCapabilities: info.videoCaps,
                    displayMaxFrameRate: info.displayMaxFrameRate,
                    presentable: presentable,
                    rateCap: rateCap)
                : try VideoStreamConfiguration.make(
                    source: source,
                    quality: quality,
                    codec: codec,
                    legacyCeiling: legacyCeiling,
                    receiverCapabilities: info.videoCaps,
                    displayMaxFrameRate: info.displayMaxFrameRate,
                    presentable: presentable,
                    rateCap: rateCap)
        }
        var selected = try select(preferredCodec(for: info, source: source))
        var pixelsWide = selected.encodedSize.width
        var pixelsHigh = selected.encodedSize.height
        let sourceDescription = "\(sourcePixelsWide)x\(sourcePixelsHigh)"
        Log.info("stream selected: \(selected.codec.uppercased()) \(pixelsWide)x\(pixelsHigh) @\(selected.framesPerSecond)fps from \(sourceDescription) quality=\(quality.rawValue)")

        let filter = SCContentFilter(display: display, excludingWindows: [])

        let config = SCStreamConfiguration()
        config.width = pixelsWide
        config.height = pixelsHigh
        // Ask for twice the stream rate (120 for a 60 Hz display, 240 for a
        // 120 Hz one): requesting exactly 1/60 makes SCK's rate limiter skip
        // frames that arrive a hair early (beat frequency) — measured ~51fps
        // instead of 60. The frame-rate limiter paces the encoder.
        config.minimumFrameInterval = CMTime(
            value: 1, timescale: CMTimeScale(max(120, 2 * selected.framesPerSecond)))
        // 420v matches the encoder's native input — skips a BGRA→YUV conversion
        // inside VideoToolbox. (`-pixfmt bgra` reverts for A/B testing.)
        config.pixelFormat = UserDefaults.standard.string(forKey: "pixfmt") == "bgra"
            ? kCVPixelFormatType_32BGRA
            : kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        if streamIsP3 {
            // Keep the P3 desktop P3 through capture; the encoder tags it
            // (VideoEncoder colorP3) so the receiver shows it as P3.
            config.colorSpaceName = CGColorSpace.displayP3
            config.colorMatrix = CGDisplayStream.yCbCrMatrix_ITU_R_709_2
        }
        // One buffer is held permanently (keyframe replay) and one sits in
        // the encoder for ~13ms — headroom prevents SCK starvation drops.
        config.queueDepth = 8
        config.showsCursor = !localCursor

        try Task.checkCancellation()
        guard !stopped else { throw CancellationError() }
        invalidateCapturePipeline(discardingLastFrame: true)
        let generation = captureGenerationNow
        let ownEncoder: VideoEncoder
        do {
            ownEncoder = try setupEncoder(selected)
        } catch where selected.codec == VideoStreamConfiguration.hevcCodec {
            // Never strand a session on HEVC: fall back to H.264 now, and
            // resize the canvas for H.264 (scheduleCanvasRebuild).
            Log.info("HEVC encoder failed (\(error.localizedDescription)); falling back to H.264")
            hevcEncoderFailed = true
            if mode == .extend { scheduleCanvasRebuild() }
            selected = try select(VideoStreamConfiguration.h264Codec)
            pixelsWide = selected.encodedSize.width
            pixelsHigh = selected.encodedSize.height
            config.width = pixelsWide
            config.height = pixelsHigh
            Log.info("stream selected: H264 \(pixelsWide)x\(pixelsHigh) @\(selected.framesPerSecond)fps from \(sourceDescription) quality=\(quality.rawValue)")
            ownEncoder = try setupEncoder(selected)
        }
        let proresActive = plan.map { setUpProRes($0, configuration: selected) } ?? false
        if proresActive, let plan {
            Log.info("stream selected: ProRes \(plan.profile.name.uppercased()) \(pixelsWide)x\(pixelsHigh) @\(selected.framesPerSecond)fps from \(sourceDescription) quality=\(quality.rawValue)")
        }
        let chosen = selected
        setActiveStreamConfiguration(chosen)
        // `queue` is also the SCK sample queue. Enqueue the selection before
        // capture starts so a new receiver sees it before the first video frame.
        queue.async { [weak self] in
            guard self?.activeStreamConfigurationSnapshot == chosen else { return }
            self?.sendStreamConfiguration(chosen)
        }

        let stream = SCStream(filter: filter, configuration: config, delegate: self)
        do {
            try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
            self.stream = stream
            try await stream.startCapture()
        } catch {
            // Don't hold the new encoder (and its ~170 MB) for a capture that
            // never started, unless an overlapping start already replaced it.
            if self.stream === stream { self.stream = nil }
            if encoder === ownEncoder { invalidateProRes() }   // not a newer start's
            encoderReference.invalidate(ifCurrent: ownEncoder)
            throw error
        }
        do {
            try Task.checkCancellation()
            guard !stopped else { throw CancellationError() }
        } catch {
            try? await stream.stopCapture()
            if self.stream === stream {
                self.stream = nil
                discardPipeline(ofCancelledStartWith: ownEncoder)
            }
            throw error
        }
        captureDisplayID = display.displayID
        lastCursorPNGHash = 0      // rotation rebuilds: re-send the sprite
        startCursorEcho()
        // A capture that came back through any path (recovery, rotation,
        // identity fallback) earns the full recovery budget again — without
        // this, a pending recovery timer that finds the stream alive exits
        // without ever resetting the counter, and the next unrelated death
        // starts with as little as one round left.
        queue.async {
            self.captureRecoveryFailures = 0
            self.waitingForConsole = false
        }
        Log.info("capture started: \(pixelsWide)x\(pixelsHigh) display \(display.displayID) generation \(generation) mode \(mode.rawValue) localCursor=\(localCursor)")
        startLinkTestIfRequested()
        let kind = lastHello?.kind ?? "device"
        proresLock.lock()
        streamStatusBase = "\(mode == .extend ? "Extending to" : "Mirroring to") \(kind) (\(pixelsWide)×\(pixelsHigh)"
        proresLock.unlock()
        await announceStreamStatus()
    }

    /// The status line, naming ProRes while it is the codec in use.
    private func announceStreamStatus() async {
        proresLock.lock()
        let base = streamStatusBase
        let proRes = proresEncoderStorage != nil
        proresLock.unlock()
        guard !base.isEmpty else { return }
        await status(base + (proRes ? " · ProRes)" : ")"))
    }

    /// What a start that was cancelled after its capture began takes down
    /// with it: the pipeline state, and its own encoder unless an
    /// overlapping start has put a newer one in its place since.
    private func discardPipeline(ofCancelledStartWith ownEncoder: VideoEncoder) {
        invalidateCapturePipeline(discardingLastFrame: true)
        if encoder === ownEncoder { invalidateProRes() }
        encoderReference.invalidate(ifCurrent: ownEncoder)
    }

    func stop() {
        stopped = true
        invalidateCapturePipeline(discardingLastFrame: true)
        stopCursorPositionEcho()
        queue.async { [weak self] in self?.stopTouchRegions() }
        inputInjector?.endScrollGestures()
        pointerHandoff?.returnPointer()
        cursorImageTimer?.cancel()
        cursorImageTimer = nil
        stream?.stopCapture { _ in }
        stream = nil
        connection?.cancel()
        connection = nil
        // Cursor-channel state is confined to `queue` (the 120Hz poll and the
        // UDP callbacks run there); tearing it down from the main actor races
        // them.
        queue.async { [weak self] in
            self?.closeCursorChannel()
            self?.audioForwarder?.stop()
            self?.audioForwarder = nil
            self?.stopUpgradeProbing()
            self?.captureRecoveryWork?.cancel()
            self?.captureRecoveryWork = nil
            // Scheduled from hello handling, which runs on `queue` too.
            self?.pendingReconfigure?.cancel()
            self?.pendingReconfigure = nil
        }
        invalidateEncoder()
        virtualDisplay = nil   // releasing it removes the display
        cancelDropReplayTimer()
        #if DEBUG
        queue.async { [weak self] in self?.cancelSettleRefinement() }
        #endif
        queue.async { [weak self] in
            self?.dialTask?.cancel()
            // Unblock a start() that is still waiting for the hello.
            self?.helloContinuation?.resume(throwing: CancellationError())
            self?.helloContinuation = nil
        }
    }

    /// Migrate the live session to another transport: swap the socket under
    /// the pipeline — virtual display, capture and encoder stay up (no
    /// display destroy/create, so no screen flash and no window reshuffle)
    /// while the connection redials over the new transport. The receiver
    /// treats it like any reconnect: the fresh connection replaces the old
    /// one and the video resyncs with a keyframe. Which transport to be on
    /// is the controller's call (cable-in upgrade, unplug failover).
    func switchTransport(to newTransport: SenderTransport) {
        queue.async { [weak self] in
            guard let self, !self.stopped else { return }
            let label = if case .tcp = newTransport { "WiFi" } else { "USB" }
            Log.info("switching \(self.endpointName) to \(label)")
            self.transport = newTransport
            var onCable = false
            if case .usb = newTransport { onCable = true }
            self.proresLock.lock()
            self.transportIsCable = onCable
            let wasDisabled = self.proresDisabled
            self.proresLock.unlock()
            if !onCable {
                // The frames are 130-830 KB: only the cable carries them.
                self.disableProRes(reason: "left the USB cable")
            } else if self.activeProRes == nil, !wasDisabled, self.lowLatencyPencilRequested {
                // The display and stream were built without the 110 cap;
                // rebuilding them mid-session would flash the screen.
                Log.info("prores: session started off the cable; low-latency Pencil from the next connection")
            }
            // Fresh grace window: if the new link can't come up either, the
            // session ends like any other disconnect instead of dialing
            // a dead transport forever.
            self.disconnectedSince = Date()
            self.connectionReady = false
            self.currentPathDirectLink = false   // the new transport re-classifies
            self.dialGeneration += 1   // a dial still in flight must not adopt
            self.connection?.cancel()
            self.connection = nil
            self.closeCursorChannel()
            self.stopUpgradeProbing()
            self.pendingSends = 0
            self.encoder?.forgetInFlight()
            self.connect()
        }
    }

    // The controller's end() is idempotent, but several detectors (grace,
    // refusals, service withdrawal) can conclude "gone" repeatedly while the
    // stop is in flight — report once so the log tells the story once.
    private var goneReported = false

    /// Declare the device gone and end the session (must be called on `queue`).
    private func reportGone(_ reason: String) {
        guard !goneReported, !stopped else { return }
        goneReported = true
        Log.info(reason)
        Task { @MainActor in self.onDisconnected?() }
    }

    /// A live connection just died (must be called on `queue`). On the
    /// direct cable link the death is almost always someone pulling the
    /// plug, and unplugging is how people intentionally end a session —
    /// falling back to WiFi would resurrect what they just killed. Every
    /// other path (WiFi, routed Ethernet, the dev loopback) keeps the
    /// redial loop: a drop there is never intent.
    private func linkDied(_ detail: String) {
        linkTestRunner?.abort("link died: \(detail)")
        if currentPathDirectLink, case .tcp = transport {
            reportGone("cable link lost (\(detail)) — unplugging means disconnect, ending session")
        } else {
            scheduleReconnect()
        }
    }

    /// (Re)decide whether the live session rides the direct host-to-host
    /// cable (must be called on `queue`). Address shape alone is not
    /// enough: on a bridged LAN a phone's Bonjour record can resolve to
    /// its fe80, and a DHCP-less switch hands out 169.254 to everyone —
    /// so the peer must also be a Mac receiver, the only receiver a TCP
    /// cable session can exist with (phones ride usbmuxd). Runs again when
    /// hello arrives: a fresh dial reaches ready before the first hello
    /// names the device.
    private func refreshDirectLinkClassification(for conn: NWConnection) {
        guard connection === conn, case .tcp = transport,
              lastHello?.device == "Mac",
              let path = conn.currentPath else {
            currentPathDirectLink = false
            return
        }
        let wired = !path.usesInterfaceType(.wifi) && !path.usesInterfaceType(.loopback)
            && !path.usesInterfaceType(.cellular)
        currentPathDirectLink = wired
            && DirectCable.isLinkLocal(path.remoteEndpoint ?? conn.endpoint)
    }

    /// A dial was actively refused (must be called on `queue`). On a session
    /// that has streamed before, enough refusals in a row prove the receiver
    /// app is gone — end now instead of waiting out the grace.
    private func dialRefused() {
        guard everConnected, !stopped else { return }
        consecutiveRefusals += 1
        if consecutiveRefusals >= refusalsBeforeGivingUp {
            reportGone("dial refused \(consecutiveRefusals)x — receiver app is gone, ending session")
        }
    }

    /// The receiver's Bonjour advertisement disappeared (the system
    /// deregisters a dead app's service within ~1s, while a suspended app
    /// keeps it). Only meaningful once the connection is already down —
    /// a live connection outranks a flapping mDNS cache. Together they
    /// prove a WiFi receiver quit, where dials just stall instead of
    /// being refused.
    func peerServiceWithdrawn() {
        queue.async { [weak self] in
            guard let self, !self.stopped, self.everConnected,
                  !self.connectionReady else { return }
            self.reportGone("service withdrawn and connection down — receiver app is gone, ending session")
        }
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        // A retired stream commonly reports its stop after the replacement is
        // already live. It must not tear down that replacement (#203).
        guard stream === self.stream else { return }
        Log.info("stream stopped with error: \(error)")
        // The user stopped this capture from the system UI (the menu bar's
        // recording indicator / "Stop Extending"). That is a disconnect, not
        // a fault: restarting capture would defy the user — and macOS
        // answers such defiance by saving display state that keeps this
        // identity from ever coming online again (#206). Hand it to the
        // controller to honor exactly like the in-app Disconnect.
        if let scError = error as? SCStreamError, scError.code == .userStopped,
           consoleIsInteractive {
            Task { @MainActor in self.onCaptureStoppedByUser?() }
            return
        }
        Task { await status("Capture stopped: \(error.localizedDescription)") }
        // E.g. display sleep can tear the virtual display down underneath the
        // stream — rebuild instead of sitting dead until an app restart.
        guard !stopped, mode == .extend else { return }
        invalidateCapturePipeline()
        self.stream = nil
        scheduleCaptureRecovery()
    }

    /// Retry until capture is back. Per issue #29 fix-plan point 1: a dead
    /// stream does NOT mean the display is gone. If our own virtual display
    /// still exists, just re-attach the capture to it — rebuilding the display
    /// (destroy+create) is what killed the NEIGHBOR's stream and ping-ponged
    /// the infinite rebuild loop. Only do a full `reconfigure` when the display
    /// is actually gone (e.g. display sleep tore it down).
    private func scheduleCaptureRecovery() {
        queue.async { [weak self] in
            guard let self, !self.stopped else { return }
            self.captureRecoveryWork?.cancel()
            let work = DispatchWorkItem { [weak self] in self?.runCaptureRecoveryRound() }
            self.captureRecoveryWork = work
            self.queue.asyncAfter(deadline: .now() + 3.0, execute: work)
        }
    }

    /// On `queue`: one recovery tick armed by `scheduleCaptureRecovery`.
    private func runCaptureRecoveryRound() {
        captureRecoveryWork = nil
        guard !stopped, !captureRecoveryInFlight, stream == nil, !releasedForRenumbering,
              let hello = lastHello else { return }
        guard consoleCanCapture else {
            if !waitingForConsole {
                waitingForConsole = true
                Log.info("capture down while the display sleeps or the screen is locked — waiting for the user before retrying")
            }
            scheduleCaptureRecovery()
            return
        }
        if waitingForConsole {
            waitingForConsole = false
            Log.info("console is back — resuming capture recovery")
        }
        captureRecoveryInFlight = true
        // Does our virtual display still exist? CGDisplayBounds returns a
        // zero rect for an unknown id, so a non-empty bounds means it's live.
        // Test isEmpty, not isNull: isNull is only true for the special
        // CGRect.null, so it reads as "live" for a dead display too and the
        // rebuild fallback below would become unreachable.
        if let vd = self.virtualDisplay,
           !CGDisplayBounds(vd.displayID).isEmpty {
            Log.info("capture died — display still present, re-attaching capture only (#29)")
            Task {
                do {
                    let display = try await self.findSCDisplay(id: vd.displayID)
                    // Capture at the display's pixel resolution (points × its
                    // scale), not SCDisplay.width (logical points) — matches setupExtend.
                    try await self.startCapture(display: display,
                                                sourcePixelsWide: vd.pixelsWide,
                                                sourcePixelsHigh: vd.pixelsHigh,
                                                receiver: hello)
                    self.needsKeyframe = true
                } catch {
                    Log.info("re-attach failed (\(error)) — falling back to full rebuild")
                    await self.reconfigure(hello)
                }
                self.queue.async { self.recoveryRoundEnded() }
            }
            return
        }
        // Display genuinely gone — full rebuild (preserves old behavior).
        Log.info("capture died — rebuilding pipeline")
        Task {
            await self.reconfigure(hello)
            self.queue.async { self.recoveryRoundEnded() }
        }
    }

    /// SCK can report `.userStopped` for stops the user did not initiate
    /// when the console goes non-interactive (screen lock, fast user
    /// switch). Only a stop from an interactive console can be a deliberate
    /// menu-bar "stop sharing"; everything else stays on the recovery path,
    /// which was already how those transitions healed before this check
    /// existed.
    private var consoleIsInteractive: Bool {
        guard let info = CGSessionCopyCurrentDictionary() as? [String: Any] else { return true }
        let onConsole = info[kCGSessionOnConsoleKey as String] as? Bool ?? true
        let locked = info["CGSSessionScreenIsLocked"] as? Bool ?? false
        return onConsole && !locked
    }

    /// Whether a recovery attempt can succeed right now. SCK finds no
    /// capturable displays while the main display sleeps or the screen is
    /// locked (display sleep drops capture seconds before the lock engages),
    /// so attempts then are doomed and must not count against the budget.
    private var consoleCanCapture: Bool {
        consoleIsInteractive && CGDisplayIsAsleep(CGMainDisplayID()) == 0
    }

    /// On `queue`: after a recovery round, re-arm the loop while capture is
    /// still down — up to the cap, then declare the session gone. A capture
    /// dead this many rounds is not coming back by itself, and ending the
    /// session (display torn down, reconnect is the user's call) beats
    /// hammering WindowServer with create/destroy cycles forever.
    private func recoveryRoundEnded() {
        captureRecoveryInFlight = false
        guard stream == nil else {
            captureRecoveryFailures = 0
            return
        }
        captureRecoveryFailures += 1
        guard captureRecoveryFailures < maxCaptureRecoveryFailures else {
            Task { await status("Capture could not be restarted") }
            reportGone("capture recovery failed \(captureRecoveryFailures)x — ending session")
            return
        }
        scheduleCaptureRecovery()
    }

    // MARK: - Connection (with retry)

    // Guards against a stale async USB dial adopting after a newer one (or a
    // migration) superseded it. Only touched on `queue`. Superseding also
    // cancels the dial itself: an accessory dial opens the app on the
    // device and holds the device for up to a minute.
    private var dialGeneration = 0 {
        didSet { dialTask?.cancel() }
    }
    private var dialTask: Task<Void, Never>?
    // Encoded output is asynchronous. Tag it with the connection that was
    // active at submission so an old WiFi frame cannot become the first video
    // payload after a live migration to cable. Only touched on `queue`.
    private var connectionGeneration: UInt64 = 0

    private func connect() {
        guard !stopped else { return }
        switch transport {
        case .tcp(let endpoint): connectTCP(endpoint)
        case .usb(let udid, let port):
            connectWired { (try await Usbmux.dial(udid: udid, port: port, queue: self.queue), nil) }
        case .accessory(let serial):
            connectWired { try await AOA.dial(serial: serial, queue: self.queue) }
        }
    }

    /// Bookkeeping shared by both transports once a connection is live.
    private func becomeReady(_ conn: NWConnection) {
        Log.info("connection ready to \(endpointName)")
        connectionGeneration &+= 1
        let readyGeneration = connectionGeneration
        // Per-session; the receiver rewound its floor with the connection.
        // Keep both cursor-side resets on the cursor queue so reconnects do
        // not race the 120 Hz sampler. Publishing the matching generation in
        // the same block lets queued samples from the retired session be
        // rejected when they eventually reach the sender queue.
        cursorQueue.async {
            self.cursorSeq = 0
            self.lastCursorSent = (-1, -1, false)
            self.cursorSessionGeneration = readyGeneration
        }
        everConnected = true
        awaitingWake = false
        consecutiveRefusals = 0
        disconnectedSince = nil
        needsKeyframe = true   // new peer needs SPS/PPS + IDR
        resetFrameRateLimiterForReconnect()
        // Announce an already-running stream before enabling frame sends on
        // this socket, so the announcement is the first thing the new peer
        // gets. Encoder completions run on `queue` like this does, so no
        // frame can slip in between.
        helloSeenOnConnection = false
        if let selected = activeStreamConfigurationSnapshot, peerAcceptsActiveCodec {
            sendStreamConfiguration(selected, on: conn)
        }
        connectionReady = true
        // Keep cached pixels: ScreenCaptureKit stays quiet on a static
        // display, and the watchdog needs them to force the reconnect IDR.
        cancelDropReplayTimer()
        // A reconnect can recreate the phone's video view with no cursor
        // sprite; the sprite is otherwise only sent on shape change, so the
        // cursor would stay invisible until the user hovers something that
        // changes it. Reset the dedup state to re-send sprite + position to
        // the fresh peer — the cursor analogue of forcing a keyframe.
        lastCursorPNGHash = 0
        lastReceived = Date()  // fresh grace period for the watchdog
        // An established connection whose interface vanishes does NOT get a
        // .failed/.waiting state update — NW keeps it and flags it non-viable
        // (field-tested: pulling the USB-C cable left the state handler
        // silent and only the 5s watchdog noticed). Viability is the prompt
        // unplug signal. Only the direct cable link acts on it: WiFi blips
        // go non-viable routinely and NW rides them out on its own, and a
        // docked Mac losing its Ethernet (undock) should fall back to WiFi,
        // not end the session.
        conn.viabilityUpdateHandler = { [weak self] viable in
            guard let self, self.connection === conn, !viable,
                  self.currentPathDirectLink else { return }
            self.linkDied("path no longer viable")
        }
        receiveControl(on: conn)
        refreshDirectLinkClassification(for: conn)
        if let path = conn.currentPath {
            let wired = !path.usesInterfaceType(.wifi) && !path.usesInterfaceType(.loopback)
                && !path.usesInterfaceType(.cellular)
            currentPathUsesWiFi = path.usesInterfaceType(.wifi)
            let names = path.availableInterfaces.map(\.name).joined(separator: ",")
            Log.info("connection path to \(endpointName): \(names) wired=\(wired) direct=\(currentPathDirectLink)")
            // A Bonjour dial that lands on loopback went to a proxy on this
            // Mac, not to the device (only a receiver on this same Mac, a
            // dev setup, also looks like this).
            if case .tcp(let endpoint) = transport, case .service = endpoint,
               path.usesInterfaceType(.loopback) {
                Log.info("connection to \(endpointName) goes through a proxy on this Mac, "
                    + "which usually can't reach the device; bypass the local network in the proxy app")
            }
            Task { @MainActor in self.onTransportPath?(wired) }
        }
        // -forceUpgradeProbe YES: dev knob — loopback runs never look like
        // WiFi, so this is the only way to exercise probe+migrate on one Mac.
        if currentPathUsesWiFi || UserDefaults.standard.bool(forKey: "forceUpgradeProbe") {
            startUpgradeProbing()
        } else {
            stopUpgradeProbing()   // already off WiFi — nothing better to find
        }
        Task { await self.status("Connected to \(self.endpointName)") }
    }

    // MARK: - Cable upgrade (PROTOCOL.md 6.4)

    /// Arm the periodic probe. Cheap when there is nothing to find: with no
    /// advertised addresses, or on the USB transport, it never fires a dial.
    private func startUpgradeProbing() {
        lastLoggedCandidates = []
        lastLoggedProbeOutcomes = []
        upgradeTimer?.cancel()
        let timer = DispatchSource.makeTimerSource(queue: queue)
        timer.schedule(deadline: .now() + 2.0, repeating: 10.0)
        timer.setEventHandler { [weak self] in self?.probeForCablePath() }
        timer.resume()
        upgradeTimer = timer
        wiredPathMonitor?.cancel()
        let monitor = NWPathMonitor(requiredInterfaceType: .wiredEthernet)
        // The handler also fires once at start with the current state; only
        // a transition to satisfied means a cable was just plugged.
        var wasSatisfied: Bool? = nil
        monitor.pathUpdateHandler = { [weak self] path in
            let satisfied = path.status == .satisfied
            defer { wasSatisfied = satisfied }
            guard let self, satisfied, wasSatisfied == false else { return }
            Log.info("local wired path appeared — probing cable paths now")
            self.probeForCablePath(force: true)
        }
        monitor.start(queue: queue)
        wiredPathMonitor = monitor
    }

    private func stopUpgradeProbing() {
        upgradeTimer?.cancel()
        upgradeTimer = nil
        wiredPathMonitor?.cancel()
        wiredPathMonitor = nil
        probeRoundGeneration += 1   // orphan any pending sweep
        upgradeProbes.forEach { $0.cancel() }
        upgradeProbes.removeAll()
    }

    /// One probe round: dial every candidate (receiver address × local
    /// interface for link-local IPv6) with WiFi forbidden. mDNS resolution
    /// stalls under interface restrictions; literal addresses do not.
    private func probeForCablePath(force: Bool = false) {
        guard !stopped, connectionReady,
              currentPathUsesWiFi || UserDefaults.standard.bool(forKey: "forceUpgradeProbe"),
              case .tcp = transport, !peerAddrs.isEmpty else { return }
        if force {
            // Something changed (peer re-hello, local interface up): a round
            // of stale candidates still in flight must not swallow this one.
            upgradeProbes.forEach { $0.cancel() }
            upgradeProbes.removeAll()
        } else {
            guard upgradeProbes.isEmpty else { return }   // a round is still in flight
        }

        // Directly-dialable addresses first (IPv4, routable IPv6): they are
        // one candidate each and usually enough. Link-local IPv6 needs a
        // local zone and fans out across interfaces, so it goes last and
        // only across interfaces that hold a link-local themselves — a cap
        // eaten by dead scopes would starve the real candidates.
        var candidates: [NWEndpoint.Host] = []
        var linkLocal: [NWEndpoint.Host] = []
        let scopes = Self.candidateInterfaceNames()
        for addr in peerAddrs {
            if addr.lowercased().hasPrefix("fe80:") {
                for iface in scopes {
                    linkLocal.append(NWEndpoint.Host("\(addr)%\(iface)"))
                }
            } else {
                candidates.append(NWEndpoint.Host(addr))
            }
        }
        candidates.append(contentsOf: linkLocal)
        guard !candidates.isEmpty else { return }
        // Log a round only when its candidate set differs from the last
        // logged one: the first round of a session and every cable-plug
        // transition show up, an unchanged set repeating every 10s does not.
        let candidateNames = candidates.prefix(16).map { "\($0)" }
        if candidateNames != lastLoggedCandidates {
            lastLoggedCandidates = candidateNames
            Log.info("probing \(candidateNames.count) candidate cable paths"
                     + " (direct \(candidates.count - linkLocal.count),"
                     + " fe80 scopes \(scopes.joined(separator: ","))) — repeats every 10s")
        }
        probeRoundGeneration += 1
        let round = probeRoundGeneration
        probeOutcomes = []

        for host in candidates.prefix(16) {
            let tcp = NWProtocolTCP.Options()
            tcp.noDelay = true
            let params = NWParameters(tls: nil, tcp: tcp)
            params.prohibitedInterfaceTypes = [.wifi, .cellular]
            params.preferNoProxies = true   // as in connectTCP
            let probe = NWConnection(host: host, port: 9000, using: params)
            upgradeProbes.append(probe)
            probe.stateUpdateHandler = { [weak self] state in
                guard let self, self.upgradeProbes.contains(where: { $0 === probe }) else { return }
                switch state {
                case .ready:
                    if let path = probe.currentPath, !path.usesInterfaceType(.wifi) {
                        self.migrate(to: probe)
                    } else {
                        self.probeOutcomes.append("\(host) ready over WiFi")
                        self.upgradeProbes.removeAll { $0 === probe }
                        probe.cancel()
                    }
                case .failed, .waiting:
                    let via = probe.currentPath?.availableInterfaces.first?.name ?? "-"
                    self.probeOutcomes.append("\(host) \(state) via \(via)")
                    self.upgradeProbes.removeAll { $0 === probe }
                    probe.cancel()
                default: break
                }
            }
            probe.start(queue: queue)
        }
        // Sweep stragglers so the next round starts clean. Generation-gated:
        // a forced round may have replaced this one, and the old sweep must
        // not cancel the new round's probes mid-dial.
        queue.asyncAfter(deadline: .now() + 3.0) { [weak self] in
            guard let self, self.probeRoundGeneration == round else { return }
            for probe in self.upgradeProbes {
                // Name it like the other outcomes: the host, without the port.
                let host = if case .hostPort(let host, _) = probe.endpoint { "\(host)" } else { "\(probe.endpoint)" }
                self.probeOutcomes.append("\(host) no answer in 3s")
            }
            self.upgradeProbes.forEach { $0.cancel() }
            self.upgradeProbes.removeAll()
            // Same rule as the candidate line: log only a changed outcome,
            // so a cable that never answers shows why without a line every 10s.
            let outcomes = self.probeOutcomes.sorted()
            if !outcomes.isEmpty, outcomes != self.lastLoggedProbeOutcomes {
                self.lastLoggedProbeOutcomes = outcomes
                Log.info("no cable path answered: " + outcomes.joined(separator: "; "))
            }
        }
    }

    /// Swap the live session onto the probed connection. Same shape as a
    /// reconnect: the receiver parks the newcomer, adopts it on our first
    /// bytes, and the abandoned WiFi socket's EOF is ignored as stale.
    private func migrate(to conn: NWConnection) {
        let names = conn.currentPath?.availableInterfaces.map(\.name)
            .joined(separator: ",") ?? "?"
        Log.info("cable path answered (\(names)) — migrating the session off WiFi")
        upgradeProbes.removeAll { $0 === conn }
        stopUpgradeProbing()
        dialGeneration += 1   // a redial in flight must not clobber this
        closeCursorChannel()  // rebuilt from the next hello on the new path
        // Close the video gate before publishing the new socket. Encoded
        // callbacks deliver on `queue` and carry the old connection generation,
        // so anything already in flight is either sent on WiFi before this
        // method runs or discarded after the generation advances below.
        connectionReady = false
        // Detach the old connection's handler BEFORE cancelling: its
        // .cancelled callback arrives after becomeReady below and would
        // reset connectionReady, silently blackholing every send on the
        // migrated connection.
        connection?.stateUpdateHandler = nil
        connection?.viabilityUpdateHandler = nil
        connection?.cancel()
        connection = conn
        conn.stateUpdateHandler = { [weak self] state in
            guard let self, self.connection === conn else { return }
            switch state {
            case .failed(let error):
                Log.info("connection failed: \(error)")
                self.connectionReady = false
                self.linkDied("failed: \(error)")
            case .waiting(let error):
                Log.info("connection waiting: \(error) — will retry")
                self.connectionReady = false
                self.linkDied("waiting: \(error)")
            case .cancelled:
                self.connectionReady = false
            default: break
            }
        }
        becomeReady(conn)
    }

    /// Local zones a link-local probe could ride: interfaces that are up,
    /// not loopback, and hold a link-local IPv6 address of their own (a
    /// scope with no fe80 of its own answers every dial with "network is
    /// down"). Names only — the probe carries the actual restriction via
    /// prohibitedInterfaceTypes.
    private static func candidateInterfaceNames() -> [String] {
        var result: [String] = []
        var list: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&list) == 0, let first = list else { return result }
        defer { freeifaddrs(list) }
        for ptr in sequence(first: first, next: { $0.pointee.ifa_next }) {
            let ifa = ptr.pointee
            let flags = Int32(ifa.ifa_flags)
            guard flags & IFF_UP != 0, flags & IFF_LOOPBACK == 0,
                  let sa = ifa.ifa_addr, sa.pointee.sa_family == UInt8(AF_INET6) else { continue }
            let name = String(cString: ifa.ifa_name)
            // anpi* completes TCP handshakes but cannot carry the stream —
            // see the matching exclusion in StreamReceiver.
            if name.hasPrefix("awdl") || name.hasPrefix("llw") || name.hasPrefix("utun")
                || name.hasPrefix("gif") || name.hasPrefix("stf")
                || name.hasPrefix("anpi") { continue }
            let isLinkLocal = sa.withMemoryRebound(to: sockaddr_in6.self, capacity: 1) {
                var a = $0.pointee.sin6_addr
                return withUnsafeBytes(of: &a) { $0[0] == 0xfe && ($0[1] & 0xc0) == 0x80 }
            }
            guard isLinkLocal else { continue }
            if !result.contains(name) { result.append(name) }
        }
        return result
    }

    private func connectTCP(_ endpoint: NWEndpoint) {
        let options = NWProtocolTCP.Options()
        options.noDelay = true   // latency matters more than throughput here
        // No interface steering: macOS already ranks a Thunderbolt Bridge or
        // Ethernet link above WiFi, so a plain dial lands on the cable when
        // there is one (field-tested: en10 chosen over en0). A WiFi-prohibited
        // pre-dial was tried and only ever hung until its timeout, adding 2s
        // to every connect. becomeReady reports which path won.
        let params = NWParameters(tls: nil, tcp: options)
        // The receiver is on the local network, never behind a proxy. A
        // system proxy (Clash, Surge and the like set one) otherwise takes
        // the dial: it connects to the proxy on loopback, the proxy can't
        // reach the device, and the session resets every few seconds.
        params.preferNoProxies = true
        let conn = NWConnection(to: endpoint, using: params)
        connection = conn
        // A dial to a withdrawn Bonjour service (receiver asleep or app
        // closed) sits in .preparing forever — it neither fails nor resolves
        // when the service later returns, observed on macOS 26. Give every
        // dial a deadline and redial fresh: a new NWConnection re-runs
        // Bonjour resolution, so the retry loop reaches the receiver the
        // moment it advertises again.
        let generation = dialGeneration
        queue.asyncAfter(deadline: .now() + 5.0) { [weak self] in
            guard let self, generation == self.dialGeneration, !self.stopped,
                  self.connection === conn, conn.state != .ready else { return }
            Log.info("dial timed out in \(conn.state) — redialing")
            self.scheduleReconnect()
        }
        conn.stateUpdateHandler = { [weak self] state in
            guard let self else { return }
            switch state {
            case .ready:
                self.becomeReady(conn)
            case .failed(let error):
                Log.info("connection failed: \(error)")
                self.connectionReady = false
                if case .posix(let code) = error, code == .ECONNREFUSED {
                    self.dialRefused()
                }
                // Dial-phase state: this connection never carried the
                // session, so its failure says nothing about a cable —
                // plain reconnect, under the grace/refusal rules.
                self.scheduleReconnect()
            case .waiting(let error):
                // On loopback there is no "path change" to wake us up again
                // (e.g. a manual -host tunnel not started yet) — treat
                // waiting as failure and poll by reconnecting.
                Log.info("connection waiting: \(error) — will retry")
                self.connectionReady = false
                // Read the queue-confined flag here (handler runs on queue),
                // not inside the detached status Task.
                let text = self.awaitingWake
                    ? "\(self.endpointName) is asleep — reconnects when it wakes…"
                    : "Waiting for receiver at \(self.endpointName)…"
                Task { await self.status(text) }
                self.scheduleReconnect()
            case .cancelled:
                self.connectionReady = false
            default:
                break
            }
        }
        conn.start(queue: queue)
    }

    /// Dial over the cable: macOS's built-in usbmuxd for iPhones and iPads,
    /// accessory mode for Android — no external tunnel needed. The dial may
    /// already have read the receiver's first message (accessory mode, where
    /// only hello proves the app opened); it is handled right after adoption.
    /// The handshake is async, so adoption is gated on `dialGeneration`.
    private func connectWired(_ dial: @escaping () async throws -> (NWConnection, Data?)) {
        dialGeneration += 1
        let generation = dialGeneration
        dialTask = Task { [weak self] in
            guard let self else { return }
            do {
                let (conn, firstMessage) = try await dial()
                queue.async {
                    guard generation == self.dialGeneration, !self.stopped else {
                        conn.cancel()
                        return
                    }
                    // A dial deadline can fire between the dial returning
                    // and this block; adopting the cancelled socket would
                    // look connected until the watchdog noticed.
                    guard conn.state == .ready else {
                        conn.cancel()
                        self.scheduleReconnect()
                        return
                    }
                    self.connection = conn
                    conn.stateUpdateHandler = { [weak self] state in
                        guard let self else { return }
                        switch state {
                        case .failed(let error):
                            Log.info("usb connection failed: \(error)")
                            self.connectionReady = false
                            self.scheduleReconnect()
                        case .cancelled:
                            self.connectionReady = false
                        default:
                            break
                        }
                    }
                    self.becomeReady(conn)
                    if let firstMessage { self.handleControl(firstMessage) }
                }
            } catch {
                queue.async {
                    guard generation == self.dialGeneration, !self.stopped else { return }
                    // Distinct guidance per failure: cable missing vs app
                    // closed. Composed on `queue`: awaitingWake lives there.
                    let hint: String
                    switch error {
                    case Usbmux.Failure.noDevice:
                        hint = "Waiting for a USB device — plug in the iPhone or iPad…"
                    case AOA.Failure.noDevice:
                        hint = "Waiting for the Android device — plug it in…"
                    case AOA.Failure.notAccessory:
                        // A locked device refuses accessory mode until unlocked.
                        hint = self.awaitingWake
                            ? "\(self.endpointName) is asleep — reconnects when it wakes…"
                            : "Unlock the Android device to connect over USB…"
                    case AOA.Failure.noApp:
                        // Every accessory dial opens the app on the device,
                        // so retrying a device that never answered would
                        // keep popping a dialog: give up unless the session
                        // already streamed (a dropped link) or waits for
                        // the device to wake (it answers once unlocked).
                        if self.awaitingWake {
                            hint = "\(self.endpointName) is asleep — reconnects when it wakes…"
                        } else if self.everConnected {
                            self.dialRefused()
                            hint = "Device found — open the OpenDisplay app on it…"
                        } else {
                            // Never answered: end like a receiver that quit, so
                            // auto-connect leaves the device alone until it is
                            // replugged or connected by hand.
                            hint = "Install OpenDisplay on the Android device and allow it to use the USB accessory"
                            if !self.goneReported, !self.stopped {
                                self.goneReported = true
                                Log.info("OpenDisplay did not open on the Android device — ending session")
                                Task { @MainActor in self.onPeerClosed?() }
                            }
                        }
                    case Usbmux.Failure.refused:
                        self.dialRefused()
                        hint = self.awaitingWake
                            ? "\(self.endpointName) is asleep — reconnects when it wakes…"
                            : "Device found — open the OpenDisplay app on it…"
                    default:
                        Log.info("usb dial failed: \(error)")
                        hint = "USB connection failed: \(error.localizedDescription)"
                    }
                    Task { await self.status(hint) }
                    self.scheduleReconnect()
                }
            }
        }
    }

    private func scheduleReconnect() {
        guard !stopped else { return }
        if everConnected {
            if let since = disconnectedSince {
                if Date().timeIntervalSince(since) > disconnectGraceSeconds {
                    reportGone("device gone for >\(Int(disconnectGraceSeconds))s — ending session")
                    return
                }
            } else {
                disconnectedSince = Date()
                Task { await status("Connection lost — retrying for \(Int(disconnectGraceSeconds))s…") }
            }
        }
        connectionReady = false
        // Whatever this session rode is gone; deciding to redial means it is
        // an ordinary reconnecting session now. A stale direct-link flag here
        // would let the first dial hiccup end the session via linkDied.
        currentPathDirectLink = false
        dialGeneration += 1   // a USB dial still in flight must not adopt
        let generation = dialGeneration
        connection?.cancel()
        connection = nil
        closeCursorChannel()   // rebuilt from the next hello
        pendingSends = 0
        encoder?.forgetInFlight()
        queue.asyncAfter(deadline: .now() + 1.0) { [weak self] in
            // Generation-guarded so a switchTransport (or another reconnect)
            // that landed in this 1s window supersedes this dial instead of
            // racing it — otherwise the queued connect() re-dials the new
            // transport, briefly running two live connections. (No bare
            // self-rescheduling asyncAfter — the pattern banned in #76.)
            guard let self, generation == self.dialGeneration, !self.stopped else { return }
            self.connect()
        }
    }

    // MARK: - Liveness (ping + watchdog)

    private func schedulePing() {
        queue.asyncAfter(deadline: .now() + 2.0) { [weak self] in
            guard let self, !self.stopped else { return }
            if self.connectionReady {
                // Liveness + send-side health for the phone's overlay.
                let elapsed = Date().timeIntervalSince(self.capWindowStart)
                let capFps = elapsed > 0 ? Int(Double(self.capFrames) / elapsed) : 0
                self.capFrames = 0
                self.capWindowStart = Date()
                let sorted = self.inputLatencies.sorted()
                let inp50 = sorted.isEmpty ? 0 : sorted[sorted.count / 2].rounded()
                let inp95 = sorted.isEmpty ? 0 : sorted[min(sorted.count - 1, Int(Double(sorted.count) * 0.95))].rounded()
                self.sendJSONFrame("{\"type\":\"ping\",\"drops\":\(self.dropsTotal),\"encDrops\":\(self.dropsEncTotal),\"netDrops\":\(self.dropsNetTotal),\"pending\":\(self.pendingSends),\"inp50\":\(inp50),\"inp95\":\(inp95),\"capFps\":\(capFps)}")
            }
            self.schedulePing()
        }
    }

    private func scheduleWatchdog() {
        queue.asyncAfter(deadline: .now() + 2.0) { [weak self] in
            guard let self, !self.stopped else { return }
            if self.connectionReady, Date().timeIntervalSince(self.lastReceived) > 5 {
                // A suspended receiver app (user switched apps) goes silent
                // like this while its kernel still accepts redials — the
                // session and display are kept on purpose so the user's
                // window arrangement survives until they come back. Genuine
                // network loss fails the redials and ends via the grace.
                if self.currentPathDirectLink, case .tcp = self.transport {
                    // Backstop for the viability handler: silence on the
                    // direct cable is an unplug (or a dead peer) — never
                    // redial onto WiFi.
                    self.linkDied("silent for >5s")
                } else {
                    Log.info("watchdog: nothing from the phone for >5s — reconnecting")
                    // Can't tell a backgrounded receiver from a brief stall here
                    // (both go silent while redials still succeed) — hedge.
                    Task { await self.status("\(self.endpointName) is silent — keeping the display (app in background or brief stall)") }
                    self.scheduleReconnect()
                }
            }
            // The disconnect grace is otherwise only evaluated when a dial
            // changes state — a dial stuck in .preparing (withdrawn Bonjour
            // service) would keep a dead session's display up forever.
            // Enforce it from here too, where the clock always ticks.
            if !self.connectionReady, self.everConnected,
               let since = self.disconnectedSince,
               Date().timeIntervalSince(since) > self.disconnectGraceSeconds {
                self.reportGone("device gone for >\(Int(self.disconnectGraceSeconds))s — ending session")
            }
            // A reconnect on a static screen produces no capture frames, so
            // the receiver would stay black — replay the last frame as IDR.
            if self.connectionReady, self.needsKeyframe,
               Date().timeIntervalSince(self.lastCaptureAt) > 1,
                let pixelBuffer = self.lastPixelBuffer {
                Log.info("static screen after reconnect to \(self.endpointName) — replaying last frame as keyframe")
                self.encode(pixelBuffer, pts: CMClockGetTime(CMClockGetHostTimeClock()),
                            generation: self.captureGenerationNow)
            }
            self.scheduleWatchdog()
        }
    }

    // MARK: - Touch passthrough regions (Mac -> receiver)

    // Where a touch on this receiver goes to a debug-Chrome tab as a real
    // touch (tools/hz120/touch-passthrough/PLAN.md). Only receivers that list
    // `touchRegions` in their hello get them. State lives on `queue`.
    private var receiverWantsTouchRegions = false
    private var touchRegionsTimer: DispatchSourceTimer?
    private var lastTouchRegionsJSON = ""

    private func startTouchRegions() {
        // `defaults write … touchPassthrough -bool false` turns it off.
        guard UserDefaults.standard.object(forKey: "touchPassthrough") as? Bool ?? true else { return }
        ChromeTouchBridge.shared.start()
        guard touchRegionsTimer == nil else { return }
        let timer = DispatchSource.makeTimerSource(queue: queue)
        timer.schedule(deadline: .now(), repeating: .milliseconds(250))
        timer.setEventHandler { [weak self] in self?.pushTouchRegions() }
        timer.resume()
        touchRegionsTimer = timer
    }

    private func stopTouchRegions() {
        touchRegionsTimer?.cancel()
        touchRegionsTimer = nil
        lastTouchRegionsJSON = ""
    }

    /// The bridge's latest snapshot for the display this session shows,
    /// normalized to it; sent only when it changed.
    private func pushTouchRegions() {
        guard connectionReady, receiverWantsTouchRegions else { return }
        let bounds = CGDisplayBounds(captureDisplayID)
        guard bounds.width > 0, bounds.height > 0 else { return }
        let regions = ChromeTouchBridge.shared.regions(on: captureDisplayID)
        func normalized(_ r: CGRect) -> String {
            let v = [(r.minX - bounds.minX) / bounds.width, (r.minY - bounds.minY) / bounds.height,
                     r.width / bounds.width, r.height / bounds.height]
            return "[" + v.map { String(format: "%.4f", $0) }.joined(separator: ",") + "]"
        }
        let json = "{\"type\":\"touchRegions\",\"include\":[\(regions.include.map(normalized).joined(separator: ","))],"
            + "\"exclude\":[\(regions.exclude.map(normalized).joined(separator: ","))]}"
        guard json != lastTouchRegionsJSON else { return }
        lastTouchRegionsJSON = json
        sendJSONFrame(json)
    }

    // MARK: - Local cursor echo (Mac -> phone)

    private func startCursorEcho() {
        guard localCursor else { return }
        let displayID = captureDisplayID
        cursorQueue.async { [weak self] in
            guard let self else { return }
            self.cursorTimer?.cancel()
            self.lastCursorSent = (-1, -1, false)
            let timer = DispatchSource.makeTimerSource(queue: self.cursorQueue)
            timer.schedule(deadline: .now(), repeating: .milliseconds(8))   // 120Hz
            timer.setEventHandler { [weak self] in
                self?.pollCursorPosition(displayID: displayID)
            }
            timer.resume()
            self.cursorTimer = timer
        }
        scheduleCursorImagePoll()
    }

    private func stopCursorPositionEcho() {
        cursorQueue.async { [weak self] in
            self?.cursorTimer?.cancel()
            self?.cursorTimer = nil
        }
    }

    /// Sprite changes (arrow ↔ I-beam ↔ resize…) must land fast or the wrong
    /// cursor shows over hot areas — poll at 30Hz on the main thread (NSCursor
    /// is AppKit), hash the raw bitmap, and only PNG-encode + send on change.
    ///
    /// A dedicated timer (cancelled+replaced here, like cursorTimer above) — not
    /// a self-rescheduling asyncAfter chain. Every rebuild re-enters
    /// startCursorEcho, and sleep/wake rebuilds happen often; a recursive chain
    /// guarded only by `stopped` would stack one extra 30Hz main-thread
    /// TIFF-encode loop per rebuild, creeping CPU to ~50% until a restart (#75).
    private func scheduleCursorImagePoll() {
        cursorImageTimer?.cancel()
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + 0.033, repeating: .milliseconds(33))
        timer.setEventHandler { [weak self] in
            guard let self, !self.stopped, self.localCursor else { return }
            self.pollCursorImage()
        }
        timer.resume()
        cursorImageTimer = timer
    }

    private func pollCursorPosition(displayID: CGDirectDisplayID) {
        guard !stopped, displayID != 0,
              let loc = CGEvent(source: nil)?.location else { return }
        let bounds = CGDisplayBounds(displayID)
        guard bounds.width > 0, bounds.height > 0 else { return }
        // A real mouse moving the pointer takes it back from touch; until
        // then the receiver draws none, like any touchscreen.
        PointerHandoff.shared.pointerSampled(at: loc)
        if bounds.contains(loc), !PointerHandoff.shared.touchOwnsPointer {
            let x = (loc.x - bounds.minX) / bounds.width
            let y = (loc.y - bounds.minY) / bounds.height
            if !lastCursorSent.visible
                || abs(x - lastCursorSent.x) > 0.0004 || abs(y - lastCursorSent.y) > 0.0004 {
                lastCursorSent = (x, y, true)
                sendCursor(String(format: "\"x\":%.4f,\"y\":%.4f,\"v\":1", x, y))
            }
        } else if lastCursorSent.visible {
            lastCursorSent.visible = false
            sendCursor("\"v\":0")
        }
    }

    /// Cursor position: UDP side channel while it is up, TCP otherwise. The
    /// datagram carries a sequence so the receiver can drop reordered ones;
    /// the TCP frame is byte-identical to the pre-side-channel wire. Never
    /// blocks: a send on a dead UDP socket just fails in its completion.
    private func sendCursor(_ fields: String) {
        cursorSeq &+= 1
        let sessionGeneration = cursorSessionGeneration
        let message = "{\"type\":\"cursor\",\(fields),\"s\":\(cursorSeq)}"
        cursorNetworkLock.lock()
        let udp = cursorConnection
        let udpReady = cursorConnectionReady
        let udpConfirmed = cursorChannelConfirmed
        let udpGeneration = cursorConnectionGeneration
        cursorNetworkLock.unlock()
        if let udp, udpReady, udpGeneration == sessionGeneration {
            udp.send(content: Data(message.utf8), completion: .contentProcessed { _ in })
            if udpConfirmed { return }
        }
        // Before the UDP ack (and whenever UDP is unavailable), retain the
        // established TCP fallback. Its queue may be busy with video, but a
        // confirmed side channel never takes this path.
        queue.async { [weak self] in
            guard let self, self.connectionGeneration == sessionGeneration else { return }
            self.sendJSONFrame(message)
        }
    }

    /// Dial the receiver's UDP cursor port (must be called on `queue`). WiFi
    /// only: usbmuxd tunnels TCP streams, there is no UDP through it. The
    /// host is the one the live TCP connection actually reached, so a
    /// Bonjour or Thunderbolt-bridged dial lands on the same interface. Any
    /// failure here is silent: the cursor keeps riding TCP.
    private func openCursorChannel(port: Int) {
        guard case .tcp = transport, let conn = connection, connectionReady,
              port > 0, port <= Int(UInt16.max),
              let udpPort = NWEndpoint.Port(rawValue: UInt16(port)) else {
            closeCursorChannel()
            return
        }
        cursorNetworkLock.lock()
        let existing = cursorConnection
        let existingPort = cursorChannelPort
        cursorNetworkLock.unlock()
        if let existing, existingPort == udpPort {
            switch existing.state {
            case .failed, .cancelled: break   // dead flow, dial again below
            default: return   // rotation re-hello: keep the flow and its sequence
            }
        }
        guard case .hostPort(let host, _)? = conn.currentPath?.remoteEndpoint else {
            Log.info("cursor channel: no remote host for \(endpointName), cursor stays on TCP")
            closeCursorChannel()
            return
        }
        closeCursorChannel()
        let params = NWParameters.udp
        params.serviceClass = .responsiveData
        let udp = NWConnection(host: host, port: udpPort, using: params)
        cursorNetworkLock.lock()
        cursorConnection = udp
        cursorChannelPort = udpPort
        cursorConnectionGeneration = connectionGeneration
        cursorNetworkLock.unlock()
        // cursorSeq is session-scoped (reset in becomeReady), not per flow:
        // TCP frames carry the same sequence, and a flow-local restart would
        // read as stale against a floor the TCP path already advanced.
        udp.stateUpdateHandler = { [weak self] state in
            guard let self else { return }
            self.cursorNetworkLock.lock()
            let isCurrent = self.cursorConnection === udp
            if isCurrent {
                switch state {
                case .ready: self.cursorConnectionReady = true
                case .failed, .waiting, .cancelled: self.cursorConnectionReady = false
                default: break
                }
            }
            self.cursorNetworkLock.unlock()
            guard isCurrent else { return }
            switch state {
            case .ready:
                Log.info("cursor channel ready: udp \(host):\(udpPort)")
                // Probe immediately: positions only flow while the cursor is
                // on the captured display, which can be minutes away — the
                // ack round-trip must not wait for that.
                self.cursorQueue.async { [weak self] in
                    guard let self else { return }
                    if self.lastCursorSent.visible {
                        self.sendCursor(String(format: "\"x\":%.4f,\"y\":%.4f,\"v\":1",
                                              self.lastCursorSent.x, self.lastCursorSent.y))
                    } else {
                        self.sendCursor("\"v\":0")
                    }
                }
                // No ack = nobody is listening (firewall, dead listener):
                // drop the channel and let the TCP fallback carry on.
                self.queue.asyncAfter(deadline: .now() + 3.0) { [weak self] in
                    guard let self else { return }
                    self.cursorNetworkLock.lock()
                    let unconfirmed = self.cursorConnection === udp
                        && !self.cursorChannelConfirmed
                    self.cursorNetworkLock.unlock()
                    guard unconfirmed else { return }
                    Log.info("cursor channel: no ack after 3s — staying on TCP")
                    self.closeCursorChannel()
                }
            case .failed(let error):
                Log.info("cursor channel failed: \(error), cursor stays on TCP")
                self.closeCursorChannel()
            case .waiting(let error):
                Log.info("cursor channel waiting: \(error), cursor stays on TCP")
            case .cancelled: break
            default:
                break
            }
        }
        udp.start(queue: queue)
    }

    private func closeCursorChannel() {
        cursorNetworkLock.lock()
        let oldConnection = cursorConnection
        cursorChannelConfirmed = false
        cursorConnectionReady = false
        cursorConnection = nil
        cursorChannelPort = nil
        cursorConnectionGeneration = 0
        cursorNetworkLock.unlock()
        oldConnection?.cancel()
    }

    private func pollCursorImage() {
        // Display size read LIVE, not snapshotted at capture start: the
        // HiDPI mode settles (and macOS re-flips it) asynchronously, and a
        // sprite normalized against the 1x size renders at half size on the
        // device. Mixing the size into the dedup hash re-sends the sprite
        // whenever the mode flips, so the proportion always heals.
        guard connectionReady, captureDisplayID != 0,
              let cursor = NSCursor.currentSystem else { return }
        let displaySize = CGDisplayBounds(captureDisplayID).size   // points, current mode
        guard displaySize.width > 0, displaySize.height > 0 else { return }
        let image = cursor.image
        guard let tiff = image.tiffRepresentation else { return }
        let hash = tiff.hashValue ^ Int(displaySize.width) &* 31
        guard hash != lastCursorPNGHash else { return }
        guard let rep = NSBitmapImageRep(data: tiff),
              let png = rep.representation(using: .png, properties: [:]),
              png.count < 24_000 else { return }
        lastCursorPNGHash = hash
        let size = image.size            // Mac points
        let hot = cursor.hotSpot
        // Normalized against the display so the phone can size/anchor the
        // sprite without knowing capture scale or HiDPI factor.
        let msg = String(format:
            "{\"type\":\"cursorImg\",\"nw\":%.5f,\"nh\":%.5f,\"ax\":%.3f,\"ay\":%.3f,\"png\":\"%@\"}",
            size.width / displaySize.width,
            size.height / displaySize.height,
            size.width > 0 ? hot.x / size.width : 0,
            size.height > 0 ? hot.y / size.height : 0,
            png.base64EncodedString())
        queue.async { self.sendJSONFrame(msg) }
    }

    // MARK: - Control messages (phone -> Mac)

    private func receiveControl(on conn: NWConnection) {
        conn.receive(minimumIncompleteLength: 4, maximumLength: 4) { [weak self] data, _, _, error in
            guard let self, error == nil, let data, data.count == 4 else {
                if let error {
                    Log.info("control receive ended: \(error)")
                    // A receive error on the live connection is fatal to it.
                    // Route through linkDied so a cable session ends instead
                    // of silently waiting for the watchdog to redial. Skip
                    // ECANCELED: that is our own cancel (stop, migrate,
                    // redial), not the link dying.
                    var isOwnCancel = false
                    if case .posix(let code) = error, code == .ECANCELED { isOwnCancel = true }
                    if let self, self.connection === conn, !isOwnCancel {
                        self.linkDied("receive failed: \(error)")
                    }
                }
                return
            }
            let len = Int(UInt32(bigEndian: data.withUnsafeBytes { $0.loadUnaligned(as: UInt32.self) }))
            guard len > 0, len < 1 << 20 else { return }
            conn.receive(minimumIncompleteLength: len, maximumLength: len) { [weak self] payload, _, _, error in
                guard let self, error == nil, let payload, payload.count == len else { return }
                self.handleControl(payload)
                self.receiveControl(on: conn)
            }
        }
    }

    private func handleControl(_ payload: Data) {
        lastReceived = Date()
        guard let obj = try? JSONSerialization.jsonObject(with: payload) as? [String: Any],
              let type = obj["type"] as? String else {
            handleUnparseableControlLogAction(
                unparseableControlLogPolicy.record(
                    payload.count,
                    at: ProcessInfo.processInfo.systemUptime
                )
            )
            return
        }
        switch type {
        case "ping":
            // Echo with our clock so the phone can estimate the offset
            // (NTP-style) and compute true end-to-end frame latency.
            if let t = obj["t"] as? Double {
                let mt = Date().timeIntervalSince1970 * 1000
                sendJSONFrame("{\"type\":\"pong\",\"t\":\(t),\"mt\":\(mt)}")
            }
        case LinkTest.ackType:
            if let seq = obj["seq"] as? Int {
                linkTestRunner?.noteAck(seq: seq, rcv: obj["rcv"] as? Double,
                                        dec: obj["dec"] as? Double, decNative: obj["decNative"] as? Double,
                                        decErr: obj["decErr"] as? Int)
            }
        case "stats":
            // Aggregated pipeline health measured on the phone — logged here
            // so one file holds both ends of the story.
            if let json = try? JSONSerialization.data(withJSONObject: obj),
               let line = String(data: json, encoding: .utf8) {
                Log.info("PHONE-STATS \(line) | mac enc↓=\(dropsEncThisWindow) net↓=\(dropsNetThisWindow) pending=\(pendingSends)\(largestFrameNote())")
                dropsEncThisWindow = 0
                dropsNetThisWindow = 0
                largestFrameThisWindow = 0
            }
        case MediaControls.brightnessType:
            if let value = obj["value"] as? Double {
                Task { @MainActor in self.onBrightness?(value) }
            }
        case "cursorAck":
            // The receiver saw our first datagram: the side channel delivers,
            // stop mirroring positions onto TCP (PROTOCOL.md 6.3).
            cursorNetworkLock.lock()
            let becameConfirmed = cursorConnection != nil && !cursorChannelConfirmed
            if becameConfirmed { cursorChannelConfirmed = true }
            cursorNetworkLock.unlock()
            if becameConfirmed {
                Log.info("cursor channel confirmed by the receiver")
            }
        case "hello":
            if let info = try? JSONDecoder().decode(PhoneInfo.self, from: payload) {
                let previous = lastHello
                lastHello = info
                helloSeenOnConnection = true
                // A fresh dial classifies before the hello names the device —
                // now that it has, decide again (see the comment on the func).
                if let conn = connection { refreshDirectLinkClassification(for: conn) }
                Task { @MainActor in self.onHello?(info) }
                updateAudioForwarding(for: info)
                if let port = info.cursorPort {
                    openCursorChannel(port: port)
                } else {
                    closeCursorChannel()
                }
                let addrs = info.addrs ?? []
                if addrs != peerAddrs {
                    let firstHello = peerAddrs.isEmpty
                    peerAddrs = addrs
                    // A re-hello with a changed address set usually means a
                    // cable was just plugged — probe now, not in up to 10s,
                    // and cancel any stale round still in flight.
                    if upgradeTimer != nil, !firstHello {
                        Log.info("receiver addrs changed (\(addrs.count)) — probing cable paths now")
                        probeForCablePath(force: true)
                    }
                }
                // Version handshake (issue #132). Reply with our identity, and
                // if the receiver is below the version we support, tell it to
                // update. Both are additive: older receivers ignore unknown
                // message types. Sending on every hello is idempotent — the
                // phone dedupes by content.
                sendWelcome()
                if let selected = activeStreamConfigurationSnapshot, peerAcceptsActiveCodec {
                    sendStreamConfiguration(selected)
                }
                receiverWantsTouchRegions = info.features?.contains(ReceiverFeature.touchRegions) == true
                lastTouchRegionsJSON = ""   // every hello gets the current regions again
                if receiverWantsTouchRegions { startTouchRegions() } else { stopTouchRegions() }
                if info.protocolVersion < WireProtocol.minSupportedPeer {
                    Log.info("receiver protocol \(info.protocolVersion) below supported \(WireProtocol.minSupportedPeer) — requesting update")
                    sendUpdateRequired(kind: info.kind)
                }
                if let continuation = helloContinuation {
                    helloContinuation = nil
                    continuation.resume(returning: info)
                } else if let previous, streamSelectionInputsChanged(from: previous, to: info) {
                    if stream != nil { scheduleReconfigure() } else { _ = noteSelectionChange() }
                }
            }
        case "touch":
            if let phase = obj["phase"] as? String,
               let x = obj["x"] as? Double,
               let y = obj["y"] as? Double {
                inputInjector?.handleTouch(phase: phase, x: x, y: y,
                                           button: obj["button"] as? String)
                if let t = obj["t"] as? Double {
                    let delta = Date().timeIntervalSince1970 * 1000 - t
                    if delta > -50, delta < 1000 {
                        inputLatencies.append(max(delta, 0))
                        if inputLatencies.count > 240 { inputLatencies.removeFirst(120) }
                    }
                }
            }
        case "scroll":
            if let dx = obj["dx"] as? Double, let dy = obj["dy"] as? Double {
                inputInjector?.handleScroll(dx: dx, dy: dy, phase: obj["phase"] as? String)
            }
        case "magnify":
            if let phase = obj["phase"] as? String {
                inputInjector?.handleMagnify(phase: phase, magnification: obj["m"] as? Double ?? 0)
            }
        case "rotate":
            if let phase = obj["phase"] as? String {
                inputInjector?.handleRotate(phase: phase, rotation: obj["rotation"] as? Double ?? 0)
            }
        case InputFeature.touches:
            // Touch passthrough: raw fingers for a debug-Chrome tab, injected
            // there as trusted touch events (touch-passthrough/PLAN.md).
            if let phase = obj["phase"] as? String, let raw = obj["points"] as? [[String: Any]] {
                let bounds = CGDisplayBounds(captureDisplayID)
                let points = raw.compactMap { p -> ChromeTouchBridge.TouchPoint? in
                    guard let id = (p["id"] as? NSNumber)?.intValue,
                          let x = (p["x"] as? NSNumber)?.doubleValue,
                          let y = (p["y"] as? NSNumber)?.doubleValue else { return nil }
                    return ChromeTouchBridge.TouchPoint(
                        id: id,
                        location: CGPoint(x: bounds.minX + x * bounds.width,
                                          y: bounds.minY + y * bounds.height),
                        radius: CGFloat((p["r"] as? NSNumber)?.doubleValue ?? 10),
                        force: (p["f"] as? NSNumber)?.doubleValue ?? 0.5)
                }
                if !ChromeTouchBridge.shared.dispatch(phase: phase, points: points) {
                    // Not over a debug-Chrome tab after all (the receiver's
                    // regions were stale): send it fresh ones at the next tick.
                    lastTouchRegionsJSON = ""
                }
            }
        case "gesture":
            if let action = obj["action"] as? String {
                inputInjector?.handleSystemAction(action)
            }
        case "pencil":
            // The iPad's synthetic probe strokes must never reach a real app:
            // without the probe canvas up, drop them before injection.
            if obj[PencilProbe.syntheticKey] as? Bool == true, !PencilProbeCanvas.isShowing { break }
            if let phase = obj["phase"] as? String,
               let x = obj["x"] as? Double,
               let y = obj["y"] as? Double {
                inputInjector?.handlePencil(
                    phase: phase, x: x, y: y,
                    pressure: obj["pressure"] as? Double ?? 0,
                    azimuth: obj["azimuth"] as? Double ?? 0,
                    altitude: obj["altitude"] as? Double ?? (.pi / 2),
                    rotation: obj["rotation"] as? Double ?? 0,
                    tool: (obj["tool"] as? String).flatMap(PencilTool.init(rawValue:)) ?? .pen,
                    probeID: (obj[PencilProbe.idKey] as? Int).map(Int64.init))
                // A predicted sample is a guess ahead of the real one: it moves
                // the pointer, but its age says nothing about the link.
                if obj[PencilWire.predictedKey] as? Bool != true, let t = obj["t"] as? Double {
                    let delta = Date().timeIntervalSince1970 * 1000 - t
                    if delta > -50, delta < 1000 {
                        inputLatencies.append(max(delta, 0))
                        if inputLatencies.count > 240 { inputLatencies.removeFirst(120) }
                    }
                }
            }
        case "proximity":
            if obj[PencilProbe.syntheticKey] as? Bool == true, !PencilProbeCanvas.isShowing { break }
            if let entering = obj["entering"] as? Bool,
               let x = obj["x"] as? Double,
               let y = obj["y"] as? Double {
                inputInjector?.handleProximity(
                    entering: entering, x: x, y: y,
                    tool: (obj["tool"] as? String).flatMap(PencilTool.init(rawValue:)) ?? .pen)
            }
        case "kf":
            // The phone's decoder lost sync (e.g. it attached mid-GOP and
            // periodic keyframes are off) — force an IDR on the next frame.
            Log.info("phone requested keyframe")
            needsKeyframe = true
        case WireMessage.sleeping:
            // The device locked and is about to close on us. Hand the
            // session to the controller right away: it tears the virtual
            // display down (returning the cursor to a visible screen) and
            // starts a wake-waiting replacement session.
            Log.info("receiver went to sleep — ending session, reconnect armed for wake")
            Task { @MainActor in self.onPeerSleeping?() }
        case WireMessage.closing:
            // The app on the device is quitting for real — end the session
            // without the silence grace and without waiting for a wake.
            Log.info("receiver app closed — ending session")
            Task { @MainActor in self.onPeerClosed?() }
        default:
            // Unknown types are a normal consequence of the additive wire
            // protocol: a newer peer can send messages this build predates.
            // Log each type once per session, never per message. A peer can
            // drive this at input rates (a pencil stroke is ~240 messages/sec),
            // so the policy also caps distinct types and reports that cap once.
            switch unknownTypeLogPolicy.record(type) {
            case .logType(let type):
                Log.info("unknown control message type: \(type) — ignoring (logged once)")
            case .logSuppression(let limit):
                Log.info("additional unknown control message types suppressed after \(limit) distinct types")
            case .none:
                break
            }
        }
    }

    private func waitForHello() async throws -> PhoneInfo {
        if let lastHello { return lastHello }
        return try await withCheckedThrowingContinuation { continuation in
            queue.async {
                if let hello = self.lastHello {
                    continuation.resume(returning: hello)
                } else {
                    self.helloContinuation = continuation
                }
            }
        }
    }

    // MARK: - Encoder setup

    /// Tear down the encoder, if any, and with it its compression session
    /// (#474). The stream has none until the next `setupEncoder`.
    private func invalidateEncoder() {
        invalidateProRes()
        encoderReference.replace(with: nil)
    }

    private func setupEncoder(_ configuration: VideoStreamConfiguration) throws -> VideoEncoder {
        // Capture recovery (re-attach) and the rebuild after display
        // renumbering start capture over a live session. End it before the
        // new one is made, so the two never hold their buffers side by side.
        invalidateEncoder()
        #if DEBUG
        if configuration.codec == VideoStreamConfiguration.hevcCodec,
           UserDefaults.standard.bool(forKey: "failHEVCSession") {   // late-fallback test knob
            throw NSError(domain: "MacSender", code: 4, userInfo: [
                NSLocalizedDescriptionKey: "HEVC encoder disabled by -failHEVCSession"])
        }
        #endif
        // Low-latency rate control, with a fallback for Macs that have none:
        // see `VideoEncoder.specifications`. (`-lowlatency NO` for A/B.)
        // Off by default: it cost throughput at every slot count and rate
        // tried (see `maxPendingEncodes(for:)`).
        let lowLatency = UserDefaults.standard.bool(forKey: "lowlatency")
        #if DEBUG
        // -bitrate <Mbps>: dev override for the wired-bitrate A/B (#322 step 1).
        let bitrateOverride = UserDefaults.standard.integer(forKey: "bitrate")
        let requested = bitrateOverride > 0 ? bitrateOverride * 1_000_000 : configuration.bitrate
        #else
        let requested = configuration.bitrate
        #endif
        // The encoder clamps too; this keeps the logged rate the real one.
        let bitrate = VideoEncoder.safeBitrate(requested)
        if bitrate != requested {
            Log.info("bitrate \(requested / 1_000_000) Mbps requested, capped at \(bitrate / 1_000_000) Mbps (VideoEncoder.maximumBitrate)")
        }
        let created: VideoEncoder
        do {
            created = try VideoEncoder(
                configuration: configuration, bitrate: bitrate,
                lowLatencyRateControl: lowLatency,
                maxInFlight: maxPendingEncodes(for: configuration),
                colorP3: streamIsP3,
                outputQueue: queue,
                onPersistentFailure: { [weak self] failing in self?.handlePersistentFailure(of: failing) })
        } catch {
            // Same domain and code as before the encoder moved out: callers
            // tell failures apart by them.
            throw NSError(domain: "MacSender", code: 4, userInfo: [
                NSLocalizedDescriptionKey: error.localizedDescription])
        }
        encoderReference.replace(with: created)
        baseBitrate = bitrate
        Log.info(Self.encoderReadyLine(configuration, bitrate: baseBitrate, quality: quality,
                                       rateControl: created.rateControl))
        return created
    }

    /// ` maxFrame=<KB>KB (<n>% of raw)` for the stats line: the largest coded
    /// frame this window against an uncompressed 4:2:0 frame of the stream's
    /// size. Empty when nothing was sent.
    private func largestFrameNote() -> String {
        guard largestFrameThisWindow > 0 else { return "" }
        let kb = largestFrameThisWindow / 1024
        guard let size = encoder?.configuration.encodedSize, size.width > 0, size.height > 0 else {
            return " maxFrame=\(kb)KB"
        }
        let raw = size.width * size.height * 3 / 2
        let percent = Double(largestFrameThisWindow) * 100 / Double(raw)
        return " maxFrame=\(kb)KB (\(String(format: "%.1f", percent))% of raw)"
    }

    /// The log line that says what a stream is encoded with. Support reads
    /// it in a user's log, and an A/B of two builds compares it.
    static func encoderReadyLine(_ configuration: VideoStreamConfiguration, bitrate: Int,
                                 quality: StreamQuality,
                                 rateControl: VideoEncoder.RateControl) -> String {
        let size = configuration.encodedSize
        return "encoder ready: \(size.width)x\(size.height) \(configuration.codec.uppercased()) \(bitrate / 1_000_000)Mbps @\(configuration.framesPerSecond)fps quality=\(quality.rawValue) lowLatencyRC=\(rateControl == .lowLatency)\(rateControl == .standardAfterFallback ? " (fallback)" : "")"
    }

    // MARK: - Capture callback

    func stream(_ stream: SCStream,
                didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
                of type: SCStreamOutputType) {
        guard stream === self.stream,
              type == .screen,
              CMSampleBufferIsValid(sampleBuffer),
              let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer)
        else { return }

        let generation = captureGenerationNow

        if capturingAnotherDisplay(sampleBuffer) {
            reattachCaptureToOwnDisplay()
            return
        }

        lastPixelBuffer = pixelBuffer
        lastCaptureAt = Date()
        capFrames += 1
        // Pencil-to-glass probe (`-pencilProbe YES`): read the barcode off the
        // captured frame to time inject → captured / displayed on this Mac's clock.
        if PencilProbeCanvas.isShowing {
            noteProbeCapture(sampleBuffer, pixelBuffer)
        }
        #if DEBUG
        scheduleSettleRefinement()
        #endif

        // No receiver, or a pipeline stage is backed up: skip this frame.
        guard connectionReady else { return }
        if shouldDropFrame(reason: "pending_encode") { return }  // encoder busy
        if shouldDropFrame(reason: "pending_sends") { return }   // TCP send queue full

        encode(pixelBuffer, pts: CMSampleBufferGetPresentationTimeStamp(sampleBuffer), generation: generation)
    }

    /// On `queue`: a handful of luma reads, never blocks beyond a short lock.
    private func noteProbeCapture(_ sampleBuffer: CMSampleBuffer, _ pixelBuffer: CVPixelBuffer) {
        let id = PencilProbe.readID(from: pixelBuffer)
        var displayTime: UInt64?
        if id != nil,
           let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false)
            as? [[SCStreamFrameInfo: Any]],
           let value = attachments.first?[.displayTime] as? NSNumber {
            displayTime = value.uint64Value   // mach absolute time
        }
        PencilProbeMacTimeline.shared.noteCapturedFrame(id: id, displayTime: displayTime)
    }

    /// On `queue`: whether this stream has been delivering some other
    /// display's picture for a sustained stretch (#391).
    private func capturingAnotherDisplay(_ sampleBuffer: CMSampleBuffer) -> Bool {
        let displayID = captureDisplayID
        guard mode == .extend, displayID != 0,
              wrongDisplayReattaches < maxWrongDisplayReattaches,
              let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false)
                as? [[SCStreamFrameInfo: Any]],
              let info = attachments.first,
              let rectDictionary = info[.screenRect] as? NSDictionary,
              let screenRect = CGRect(dictionaryRepresentation: rectDictionary)
        else { return false }
        let expected = CGDisplayBounds(displayID)
        guard captureSourceCheck.frame(screenRect: screenRect, expected: expected) else { return false }
        wrongDisplayReattaches += 1
        Log.info("capture of display \(displayID) is delivering \(screenRect), not its own \(expected)"
            + " — re-attaching capture (#391, \(wrongDisplayReattaches)/\(maxWrongDisplayReattaches))")
        if wrongDisplayReattaches == maxWrongDisplayReattaches {
            Log.info("capture keeps landing on another display — no further checks this session (#391)")
        }
        return true
    }

    /// On `queue`: drop the misbound stream and let the recovery loop attach
    /// a fresh one to our display. A new SCShareableContent lookup resolves
    /// the display correctly; the running stream is what went wrong.
    private func reattachCaptureToOwnDisplay() {
        guard !stopped, mode == .extend, let stream else { return }
        // The last frame is the other display's picture: never replay it.
        invalidateCapturePipeline(discardingLastFrame: true)
        self.stream = nil
        stream.stopCapture { _ in }
        scheduleCaptureRecovery()
    }

    private func isPipelineBackedUp() -> Bool {
        pipelineLock.lock()
        defer { pipelineLock.unlock() }
        return encoderIsBusy || pendingSends >= maxPendingSends
    }

    /// Schedule (or reset) a one-shot replay of `lastPixelBuffer` after drops.
    private func scheduleDropReplayTimer() {
        dropReplayTimer?.cancel()
        let timer = DispatchSource.makeTimerSource(queue: queue)
        // A pacing drop may be the final changed capture frame. Retry after
        // one selected frame interval so it is admitted without adding a
        // fixed delay that is too short for slower receiver envelopes.
        let framesPerSecond = activeStreamConfigurationSnapshot?.framesPerSecond ?? 60
        let delay = max(1, Int(ceil(1_000 / Double(framesPerSecond))))
        timer.schedule(deadline: .now() + .milliseconds(delay))
        timer.setEventHandler { [weak self] in
            guard let self else { return }
            self.dropReplayTimer = nil
            self.replayLastFrameAfterDrop()
        }
        timer.resume()
        dropReplayTimer = timer
    }

    private func cancelDropReplayTimer() {
        dropReplayTimer?.cancel()
        dropReplayTimer = nil
    }

    #if DEBUG
    /// Restart the settle countdown (must be called on `queue`). A changed
    /// frame also ends any refinement in progress and restores the base rate
    /// before that frame is encoded.
    private func scheduleSettleRefinement() {
        guard refineFrames > 0 else { return }
        cancelSettleRefinement()
        let timer = DispatchSource.makeTimerSource(queue: queue)
        let interval = max(1, Int(ceil(1_000 / Double(activeStreamConfigurationSnapshot?.framesPerSecond ?? 60))))
        timer.schedule(deadline: .now() + .milliseconds(refineIdleMs),
                       repeating: .milliseconds(interval))
        refineRemaining = refineFrames
        timer.setEventHandler { [weak self] in self?.refineStep() }
        timer.resume()
        refineTimer = timer
    }

    private func cancelSettleRefinement() {
        guard let timer = refineTimer else { return }
        timer.cancel()
        refineTimer = nil
        if refineRemaining < refineFrames { setEncoderBitrate(baseBitrate) }
        refineRemaining = 0
    }

    private func refineStep() {
        guard !stopped, connectionReady, let pixelBuffer = lastPixelBuffer else {
            cancelSettleRefinement()
            return
        }
        // Wait out backpressure; the timer ticks again one frame later.
        if isPipelineBackedUp() { return }
        if refineRemaining == refineFrames {
            setEncoderBitrate(Int(Double(baseBitrate) * refineBoost))
            Log.info("settle refinement: \(refineFrames) frames at \(refineBoost)x")
        }
        refineRemaining -= 1
        encode(pixelBuffer, pts: CMClockGetTime(CMClockGetHostTimeClock()),
               generation: captureGenerationNow)
        if refineRemaining <= 0 {
            refineTimer?.cancel()
            refineTimer = nil
            setEncoderBitrate(baseBitrate)
        }
    }

    private func setEncoderBitrate(_ bitrate: Int) {
        encoder?.setBitrate(bitrate)
    }
    #endif

    /// Re-encode the most recent pixel buffer once backpressure clears.
    private func replayLastFrameAfterDrop() {
        guard !stopped, connectionReady, let pixelBuffer = lastPixelBuffer else { return }
        if isPipelineBackedUp() {
            scheduleDropReplayTimer()
            return
        }
        encode(pixelBuffer, pts: CMClockGetTime(CMClockGetHostTimeClock()),
               generation: captureGenerationNow)
    }

    /// Drop when encode or send pipeline is busy.
    /// Pre-encode drops are invisible to the decoder — the H.264 reference
    /// chain stays intact, so the next frame can be a normal P-frame (n → n+2).
    /// Do NOT force keyframes here; that causes IDR pulsing / blockiness.
    private func shouldDropFrame(reason: String) -> Bool {
        pipelineLock.lock()
        let drop: Bool
        switch reason {
        case "pending_encode":
            drop = encoderIsBusy
        case "pending_sends":
            drop = pendingSends >= maxPendingSends
        default:
            drop = false
        }
        pipelineLock.unlock()
        guard drop else { return false }
        scheduleDropReplayTimer()
        switch reason {
        case "pending_encode":
            activeProRes?.noteBusyDrop()
            dropsEncThisWindow += 1
            dropsEncTotal += 1
        case "pending_sends":
            dropsNetThisWindow += 1
            dropsNetTotal += 1
        default:
            break
        }
        return true
    }

    private func encode(_ pixelBuffer: CVPixelBuffer, pts: CMTime, generation: UInt64) {
        guard generation == captureGenerationNow, let encoder else { return }
        guard shouldSubmitFrame(at: CMTimeGetSeconds(pts)) else {
            // Preserve the latest changed frame if capture goes idle before the
            // next admission slot; the existing replay path sends it later.
            scheduleDropReplayTimer()
            return
        }
        let deliveryGeneration = connectionGeneration
        // Keyframe requests stay in `needsKeyframe` for the fallback: every
        // ProRes frame is self-contained.
        if let prores = activeProRes {
            encodeProRes(prores, pixelBuffer, pts: pts, generation: generation,
                         deliveryGeneration: deliveryGeneration)
            return
        }
        let forceKeyframe = needsKeyframe
        if forceKeyframe { needsKeyframe = false }
        let submission = encoder.encode(pixelBuffer, pts: pts, forceKeyframe: forceKeyframe) { [weak self] result in
            // On `queue`, in the turn in which the encoder stops counting the
            // frame as in flight: it becomes a pending send without an
            // observable backpressure gap, and socket replacement,
            // `streamConfig` and the first video payload keep a single total
            // order. Frames encoded for a retired capture or connection are
            // dropped; `becomeReady` forces the next admitted frame to be an IDR.
            guard let self, case .success(let frame) = result,
                  self.captureGenerationNow == generation,
                  self.connectionGeneration == deliveryGeneration else { return }
            let capturedAtMs = Int64(frame.submittedAt.timeIntervalSince1970 * 1000)
            let sndMs = Int64(frame.emittedAt.timeIntervalSince1970 * 1000)
            var framed = Data("{\"cap\":\(capturedAtMs),\"snd\":\(sndMs)}".utf8)
            framed.append(frame.data)
            self.largestFrameThisWindow = max(self.largestFrameThisWindow, frame.data.count)
            self.sendFramedOnQueue(framed)
        }
        switch submission {
        case .submitted:
            // Encode submission commits this frame to the pipeline; stale in-flight
            // encodes started before a drop won't reach here again, so cancel replay.
            cancelDropReplayTimer()
        case .busy:
            // Only a caller that did not check backpressure first gets here
            // (the watchdog's keyframe replay). Keep the keyframe request and
            // let the replay path retry once the encoder is free.
            if forceKeyframe { needsKeyframe = true }
            scheduleDropReplayTimer()
        case .invalidated:
            // Replaced since the guard above: as if there had been no encoder.
            if forceKeyframe { needsKeyframe = true }
        case .failed:
            // Counted and logged by the encoder.
            break
        }
    }

    /// The ProRes twin of the HEVC submit and completion in `encode`.
    private func encodeProRes(_ prores: ProResEncoder, _ pixelBuffer: CVPixelBuffer, pts: CMTime,
                              generation: UInt64, deliveryGeneration: UInt64) {
        let submission = prores.encode(pixelBuffer, pts: pts) { [weak self, weak prores] result in
            // On `queue`, with the same checks as the HEVC completion.
            guard let self, let prores,
                  self.captureGenerationNow == generation,
                  self.connectionGeneration == deliveryGeneration,
                  self.activeProRes === prores else { return }
            switch result {
            case .failure(let error):
                self.disableProRes(prores, reason: "\(error)")
            case .success(let frame):
                guard frame.data.count <= ProResStream.maxFrameBytes else {
                    // A few in a row means the content is too busy for the
                    // cable at this profile: back to HEVC, not a frozen picture.
                    if prores.noteOversizeDrop() >= 3 {
                        self.disableProRes(prores, reason: "3 frames over \(ProResStream.maxFrameBytes / 1000) KB in a row")
                    }
                    return
                }
                prores.noteSent()
                let payload = ProResStream.payload(
                    captureMs: Double(Int64(frame.submittedAt.timeIntervalSince1970 * 1000)),
                    sendMs: Double(Int64(frame.emittedAt.timeIntervalSince1970 * 1000)),
                    fourCC: prores.profile.fourCC,
                    width: prores.width, height: prores.height, frame: frame.data)
                self.largestFrameThisWindow = max(self.largestFrameThisWindow, frame.data.count)
                self.sendFramedOnQueue(payload)
            }
        }
        switch submission {
        case .submitted:
            cancelDropReplayTimer()
        case .busy:
            prores.noteBusyDrop()
            scheduleDropReplayTimer()
        case .invalidated:
            break
        case .failed(let status):
            disableProRes(prores, reason: "VTCompressionSessionEncodeFrame failed (OSStatus \(status))")
        }
    }

    /// Back to HEVC for the rest of the session. The HEVC encoder is still
    /// alive; it needs an IDR because it has not seen a frame since the switch.
    private func disableProRes(_ prores: ProResEncoder, reason: String) {
        proresLock.lock()
        guard proresEncoderStorage === prores else { proresLock.unlock(); return }
        proresEncoderStorage = nil
        proresDisabled = true
        proresLock.unlock()
        prores.invalidate()
        needsKeyframe = true
        Log.info("prores: off (\(reason)), back to HEVC")
        Task { await self.announceStreamStatus() }
    }

    /// The same, for whichever encoder is live (a no-op without one).
    private func disableProRes(reason: String) {
        guard let prores = activeProRes else { return }
        disableProRes(prores, reason: reason)
    }

    private func invalidateProRes() {
        proresLock.lock()
        let old = proresEncoderStorage
        proresEncoderStorage = nil
        proresLock.unlock()
        old?.invalidate()
    }

    /// The everyday setting (`ProResStream.everydayKey`; `-lowLatencyPencil
    /// YES|NO` reads through the same defaults).
    private var lowLatencyPencilRequested: Bool {
        UserDefaults.standard.bool(forKey: ProResStream.everydayKey)
    }

    /// The hardware encoder IDs VideoToolbox lists on this Mac, read once.
    private static let listedEncoderIDs: Set<String> = {
        var list: CFArray?
        guard VTCopyVideoEncoderList(nil, &list) == noErr,
              let entries = list as? [[String: Any]] else { return [] }
        return Set(entries.compactMap { $0[kVTVideoEncoderList_EncoderID as String] as? String })
    }()

    struct ProResPlan {
        let mode: ProResEncoder.Mode
        let profile: ProResStream.Profile
    }

    /// Whether this session streams ProRes, decided from the setting (or the
    /// debug `-proresEncoder` knob), the cable, the receiver's hello and the
    /// Mac's encoders. The caller applies the 110 fps cap exactly when this is
    /// non-nil, so ProRes never runs uncapped. `logging` says why not when the
    /// setting is on but the stream stays HEVC.
    private func proresPlan(for info: PhoneInfo, logging: Bool) -> ProResPlan? {
        var mode = ProResEncoder.Mode.hw
        var profile = ProResStream.profile(named: nil)   // everyday: LT
        var requested = lowLatencyPencilRequested
        #if DEBUG
        if let knob = UserDefaults.standard.string(forKey: ProResStream.encoderKey),
           let knobMode = ProResEncoder.Mode(rawValue: knob) {
            mode = knobMode
            profile = ProResStream.profile(named: UserDefaults.standard.string(forKey: ProResStream.profileKey))
            requested = true
        }
        #endif
        guard requested else { return nil }
        proresLock.lock()
        let blocked = proresDisabled || proresEncoderStorage != nil
        let onCable = transportIsCable
        proresLock.unlock()
        guard !blocked else { return nil }
        func refuse(_ why: String) -> ProResPlan? {
            if logging { Log.info("prores: setting on but \(why)") }
            return nil
        }
        guard onCable else { return refuse("not on the USB cable") }
        guard info.features?.contains(ProResStream.helloFeature) == true else {
            return refuse("receiver didn't announce \(ProResStream.helloFeature)")
        }
        if mode == .hw, !Self.listedEncoderIDs.contains(profile.hardwareEncoderID) {
            return refuse("no ProRes hardware encoder")
        }
        return ProResPlan(mode: mode, profile: profile)
    }

    /// Creates the encoder for a plan; false leaves the stream on HEVC.
    private func setUpProRes(_ plan: ProResPlan, configuration: VideoStreamConfiguration) -> Bool {
        let size = configuration.encodedSize
        do {
            let created = try ProResEncoder(
                mode: plan.mode, profile: plan.profile, width: size.width, height: size.height,
                maxInFlight: maxPendingEncodes(for: configuration), outputQueue: queue)
            proresLock.lock()
            // The cable may have gone while the encoder was being built.
            let onCable = transportIsCable
            if onCable { proresEncoderStorage = created }
            proresLock.unlock()
            guard onCable else {
                created.invalidate()
                Log.info("prores: off (left the USB cable), back to HEVC")
                return false
            }
            Log.info("prores: active \(plan.mode.rawValue) \(plan.profile.name) \(plan.profile.fourCC) \(size.width)x\(size.height)")
            return true
        } catch {
            proresLock.lock()
            proresDisabled = true
            proresLock.unlock()
            Log.info("prores: off (\(error)), back to HEVC")
            return false
        }
    }

    // Runs on `queue`, where the policy and the control connection both live.
    private func handleUnparseableControlLogAction(_ action: ThrottledLogPolicy<Int>.Action) {
        switch action {
        case .report(let report):
            reportUnparseableControl(report)
        case .schedule(let delay):
            queue.asyncAfter(deadline: .now() + delay) { [weak self] in
                self?.flushUnparseableControlLog()
            }
        case .none:
            break
        }
    }

    private func flushUnparseableControlLog() {
        if let report = unparseableControlLogPolicy.flush(at: ProcessInfo.processInfo.systemUptime) {
            reportUnparseableControl(report)
        }
    }

    private func reportUnparseableControl(_ report: ThrottledLogPolicy<Int>.Report) {
        Log.info("unparseable control message (\(report.detail) bytes, \(report.count) since last report)")
    }

    // MARK: - Wire framing: [4-byte big-endian length][payload]

    /// Control messages on the video channel (pong etc.) — framed JSON without
    /// start codes; the receiver routes payloads starting with '{'.
    // MARK: - Power actions

    /// Ask the receiver to shut down (PROTOCOL.md 6.6). Only offered when
    /// its current hello lists the action; the receiver says "closing" and
    /// the existing handler ends the session, or the cable drop does if the
    /// goodbye never arrives.
    func requestPower(_ action: PowerAction) {
        queue.async { [weak self] in
            guard let self else { return }
            Log.info("asking the receiver to \(action.rawValue)")
            self.sendJSONFrame("{\"type\":\"\(WireMessage.power)\",\"action\":\"\(action.rawValue)\"}")
        }
    }

    // MARK: - Version handshake (issue #132)

    /// Identify ourselves to the receiver: our protocol version, the oldest
    /// receiver version we still support, and the input features we handle.
    private func sendWelcome() {
        let input = InputFeature.sender.map { "\"\($0)\"" }.joined(separator: ",")
        let actions = SystemAction.allCases.map { "\"\($0.rawValue)\"" }.joined(separator: ",")
        sendJSONFrame("{\"type\":\"\(WireMessage.welcome)\",\"pv\":\(WireProtocol.version),\"min\":\(WireProtocol.minSupportedPeer),\"input\":[\(input)],\"actions\":[\(actions)]}")
    }

    /// Announce the operating point before video. Legacy receivers ignore the
    /// unknown control type and continue decoding the unchanged H.264 stream.
    private func sendStreamConfiguration(_ configuration: VideoStreamConfiguration,
                                         on readyConnection: NWConnection? = nil) {
        let selected: [String: Any] = [
            "type": WireMessage.streamConfig,
            "codec": configuration.codec,
            "width": configuration.encodedSize.width,
            "height": configuration.encodedSize.height,
            "framesPerSecond": configuration.framesPerSecond,
            // The stream's colours (additive): a receiver with a P3 layer
            // switches it to Display P3 only when the stream really is P3.
            "colorSpace": streamIsP3 ? "displayP3" : "sRGB",
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: selected),
              let json = String(data: data, encoding: .utf8) else { return }
        if let readyConnection {
            sendJSONFrame(json, on: readyConnection)
        } else {
            sendJSONFrame(json)
        }
    }

    /// Ask the receiver to update (built via JSONSerialization because the
    /// message text is user-facing prose). Dormant while minSupportedPeer is
    /// 1, but the copy must fit the platform the day a floor is raised: a
    /// Mac receiver updates via Sparkle/the site, not the App Store.
    private func sendUpdateRequired(kind: String) {
        let isMac = kind == "Mac"
        let dict: [String: Any] = [
            "type": WireMessage.updateRequired,
            "target": isMac ? "mac" : "ios",
            "store": isMac ? "https://opendisplay.app" : AppStore.updateURL.absoluteString,
            "message": isMac
                ? "The OpenDisplay Receiver app on that Mac is too old for this Mac. Use Check for Updates… there to reconnect."
                : "This \(kind) app is too old for this Mac. Update OpenDisplay from the App Store to reconnect.",
        ]
        if let data = try? JSONSerialization.data(withJSONObject: dict),
           let json = String(data: data, encoding: .utf8) {
            sendJSONFrame(json)
        }
    }

    /// The virtual display's id, 0 when there is none. Any thread.
    var virtualDisplayID: CGDirectDisplayID { publishedDisplayID.withLock { $0 } }

    /// Set the receiver's brightness (0...1). Only for a receiver whose hello
    /// had `brightness`; any other never hears of it.
    func sendBrightness(_ value: Double) {
        queue.async { [weak self] in
            guard let self, self.lastHello?.brightness != nil else { return }
            let v = BrightnessState.clamp(value)
            self.sendJSONFrame("{\"type\":\"\(MediaControls.brightnessType)\",\"value\":\(String(format: "%.4f", v))}")
        }
    }

    /// Start, retarget or stop the sound connection to match the hello (on `queue`).
    private func updateAudioForwarding(for info: PhoneInfo) {
        guard let port = info.audioPort, port > 0, port <= Int(UInt16.max),
              let token = info.audioToken, !token.isEmpty else {
            audioForwarder?.stop()
            audioForwarder = nil
            return
        }
        // The audio port is reached the way the main connection is: through
        // usbmuxd on the cable, or the same host over the network.
        let dial: AudioDial
        switch transport {
        case .usb(let udid, _):
            dial = .usb(udid: udid)
        case .tcp:
            guard case .hostPort(let host, _)? = connection?.currentPath?.remoteEndpoint else {
                Log.info("audio: no remote host for \(endpointName), no sound")
                return
            }
            dial = .tcp(host: host)
        case .accessory:
            return
        }
        if audioForwarder == nil { audioForwarder = AudioForwarder(label: endpointName) }
        audioForwarder?.update(dial: dial, port: UInt16(port), token: token)
    }

    private func sendJSONFrame(_ json: String) {
        guard let connection, connectionReady else { return }
        sendJSONFrame(json, on: connection)
    }

    /// Send on a connection whose `.ready` callback is currently being
    /// handled, before `connectionReady` opens the video path.
    private func sendJSONFrame(_ json: String, on connection: NWConnection) {
        let payload = Data(json.utf8)
        var header = UInt32(payload.count).bigEndian
        var frame = Data(bytes: &header, count: 4)
        frame.append(payload)
        connection.send(content: frame, completion: .contentProcessed { _ in })
    }

    // USB link test (`-linkTest YES`, Mac/LinkTestRunner.swift): filler frames
    // through the video framing, no encoder. Queue-confined; once per launch.
    private var linkTestRunner: LinkTestRunner?

    private func startLinkTestIfRequested() {
        guard UserDefaults.standard.bool(forKey: LinkTest.defaultsKey) else { return }
        queue.async {
            guard self.linkTestRunner == nil else { return }
            let runner = LinkTestRunner { [weak self] payload, done in
                self?.queue.async {
                    guard let self, let connection = self.connection, self.connectionReady else {
                        done(NSError(domain: "LinkTest", code: 1,
                                     userInfo: [NSLocalizedDescriptionKey: "no ready connection"]))
                        return
                    }
                    var header = UInt32(payload.count).bigEndian
                    var frame = Data(bytes: &header, count: 4)
                    frame.append(payload)
                    connection.send(content: frame, completion: .contentProcessed { done($0) })
                }
            }
            self.linkTestRunner = runner
            runner.start(after: 3)
        }
    }

    private func sendFramedOnQueue(_ payload: Data) {
        guard let connection, connectionReady else { return }
        guard peerAcceptsActiveCodec else {
            needsKeyframe = true   // the frame after the confirming hello must be an IDR
            return
        }
        var header = UInt32(payload.count).bigEndian
        var frame = Data(bytes: &header, count: 4)
        frame.append(payload)
        pendingSends += 1
        connection.send(content: frame, completion: .contentProcessed { [weak self] error in
            guard let self else { return }
            self.pendingSends -= 1
            if let error {
                Log.info("send error: \(error)")
                return
            }
            self.framesSent += 1
            self.bytesSent += frame.count
            // Report stats roughly once a second.
            let elapsed = Date().timeIntervalSince(self.statsWindowStart)
            if elapsed >= 1.0 {
                let mbps = Double(self.bytesSent) * 8 / elapsed / 1_000_000
                let frames = self.framesSent
                self.bytesSent = 0
                self.statsWindowStart = Date()
                Task { @MainActor in self.onStats?(frames, mbps) }
            }
        })
    }

    // MARK: - Helpers

    private func status(_ text: String) async {
        await MainActor.run { onStatus?(text) }
    }

    private var activeStreamConfigurationSnapshot: VideoStreamConfiguration? {
        pipelineLock.lock()
        defer { pipelineLock.unlock() }
        return activeStreamConfiguration
    }

    private func setActiveStreamConfiguration(_ configuration: VideoStreamConfiguration) {
        pipelineLock.lock()
        activeStreamConfiguration = configuration
        frameRateLimiter = FrameRateLimiter(framesPerSecond: configuration.framesPerSecond)
        pipelineLock.unlock()
    }

    private func resetFrameRateLimiterForReconnect() {
        pipelineLock.lock()
        if let configuration = activeStreamConfiguration {
            frameRateLimiter = FrameRateLimiter(framesPerSecond: configuration.framesPerSecond)
        }
        pipelineLock.unlock()
    }

    private func shouldSubmitFrame(at time: Double) -> Bool {
        pipelineLock.lock()
        let shouldSubmit = frameRateLimiter.shouldSubmit(at: time)
        pipelineLock.unlock()
        return shouldSubmit
    }

    /// Invalidate the retired ScreenCaptureKit/VideoToolbox callbacks before
    /// changing the display or encoder they feed.
    private func invalidateCapturePipeline(discardingLastFrame: Bool = false) {
        pipelineLock.lock()
        captureGeneration &+= 1
        activeStreamConfiguration = nil
        frameRateLimiter = FrameRateLimiter(framesPerSecond: 60)
        pipelineLock.unlock()
        captureDisplayID = 0
        queue.async { self.captureSourceCheck = CaptureSourceCheck() }
        if discardingLastFrame {
            lastPixelBuffer = nil
            lastCaptureAt = .distantPast
        }
    }
}

#if DEBUG
// MARK: - Test seams
//
// For MacTests: what the sender does with its encoder's answers, without a
// receiver, a display or a capture. Each seam only forwards to the private
// member it names. Those marked "on `queue`" must be called inside
// `onQueueForTesting`, like the capture callback and the timers call them.
@available(macOS 14.0, *)
extension MacSender {
    func onQueueForTesting<T>(_ body: () throws -> T) rethrows -> T {
        try queue.sync(execute: body)
    }

    var encoderForTesting: VideoEncoder? { encoder }

    func setupEncoderForTesting(_ configuration: VideoStreamConfiguration) throws -> VideoEncoder {
        try setupEncoder(configuration)
    }

    /// On `queue`.
    var needsKeyframeForTesting: Bool {
        get { needsKeyframe }
        set { needsKeyframe = newValue }
    }

    /// On `queue`: one frame, the way the capture callback submits it.
    func encodeForTesting(_ pixelBuffer: CVPixelBuffer, pts: CMTime) {
        encode(pixelBuffer, pts: pts, generation: captureGenerationNow)
    }

    /// On `queue`.
    func scheduleReconnectForTesting() {
        scheduleReconnect()
    }

    /// On `queue`.
    func handlePersistentFailureForTesting(of failing: VideoEncoder) {
        handlePersistentFailure(of: failing)
    }

    var hevcEncoderFailedForTesting: Bool { hevcEncoderFailed }

    func discardPipelineForTesting(ofCancelledStartWith ownEncoder: VideoEncoder) {
        discardPipeline(ofCancelledStartWith: ownEncoder)
    }
}
#endif
