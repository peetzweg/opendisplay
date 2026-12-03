import Foundation
import QuartzCore
import UIKit

/// Synthetic Apple Pencil strokes for the Pencil-to-glass probe (debug only,
/// `-pencilProbe synthetic`). Draws a circle in the stroke area the Mac's probe
/// canvas leaves clear (see PencilProbe).
///
/// Safety rule: it only generates while the Mac supports the pencil wire AND
/// the iPad can read the probe canvas's barcode off the stream, so it can never
/// inject strokes into a real app. If the canvas disappears mid-stroke the
/// stroke is ended at once.
///
/// Main thread only. The display link retains this object, so the owner must
/// call `stop()`.
final class PencilProbeGenerator: NSObject {
    private enum Phase { case idle, stroking, pausing }

    private static let strokeDuration: CFTimeInterval = 2.0
    private static let pauseDuration: CFTimeInterval = 0.5
    private static let revolution: CFTimeInterval = 1.5
    /// Samples per tick: two per 120 Hz tick = 240 Hz, like coalesced Pencil samples.
    private static let samplesPerTick = 2

    private weak var receiver: StreamReceiver?
    private var link: CADisplayLink?
    private var phase: Phase = .idle
    private var phaseStart: CFTimeInterval = 0
    private var lastTick: CFTimeInterval = 0
    private var lastPosition = (x: PencilProbe.strokeCenter.x + PencilProbe.strokeRadius,
                                y: PencilProbe.strokeCenter.y)
    private var running = false

    init(receiver: StreamReceiver) {
        self.receiver = receiver
        super.init()
    }

    func start() {
        guard link == nil else { return }
        let link = CADisplayLink(target: self, selector: #selector(tick(_:)))
        if #available(iOS 15.0, *) {
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 120, maximum: 120, preferred: 120)
        } else {
            link.preferredFramesPerSecond = 120
        }
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    func stop() {
        link?.invalidate()
        link = nil
        if phase == .stroking { endStroke() }
        phase = .idle
    }

    @objc private func tick(_ link: CADisplayLink) {
        guard let receiver else { stop(); return }
        let now = link.timestamp
        let ready = receiver.macSupportsPencilWire && receiver.pencilProbe.readyToGenerate
        if ready != running {
            running = ready
            Log.info(ready ? "pencil probe: generator running"
                           : "pencil probe: generator paused (no readable canvas)")
        }
        guard ready else {
            if phase == .stroking { endStroke() }
            phase = .idle
            return
        }

        switch phase {
        case .idle:
            beginStroke(at: now)
        case .stroking:
            let elapsed = now - phaseStart
            if elapsed >= Self.strokeDuration {
                endStroke()
                phase = .pausing
                phaseStart = now
                return
            }
            // Two samples spread over the tick interval, ending at `now`.
            let dt = lastTick > 0 ? min(now - lastTick, 0.05) : 1.0 / 120
            for i in 0..<Self.samplesPerTick {
                let t = now - dt * Double(Self.samplesPerTick - 1 - i) / Double(Self.samplesPerTick)
                send("move", at: t)
            }
            lastTick = now
        case .pausing:
            if now - phaseStart >= Self.pauseDuration { beginStroke(at: now) }
        }
    }

    private func position(at time: CFTimeInterval) -> (x: Double, y: Double) {
        let angle = 2 * Double.pi * (time - phaseStart) / Self.revolution
        return (PencilProbe.strokeCenter.x + PencilProbe.strokeRadius * cos(angle),
                PencilProbe.strokeCenter.y + PencilProbe.strokeRadius * sin(angle))
    }

    private func beginStroke(at now: CFTimeInterval) {
        phase = .stroking
        phaseStart = now
        lastTick = now
        lastPosition = position(at: now)
        receiver?.sendProximity(entering: true, x: lastPosition.x, y: lastPosition.y,
                                tool: .pen, synthetic: true)
        send("down", at: now)
    }

    private func endStroke() {
        send("up", at: nil)
        receiver?.sendProximity(entering: false, x: lastPosition.x, y: lastPosition.y,
                                tool: .pen, synthetic: true)
        phase = .pausing
        phaseStart = CACurrentMediaTime()
    }

    private func send(_ phaseName: String, at time: CFTimeInterval?) {
        if let time { lastPosition = position(at: time) }
        receiver?.sendPencil(phase: phaseName, x: lastPosition.x, y: lastPosition.y,
                             pressure: 0.5, azimuth: 0, altitude: 1.0,
                             rotation: 0, tool: .pen, synthetic: true)
    }
}
