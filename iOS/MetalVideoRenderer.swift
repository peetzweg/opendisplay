// MetalVideoRenderer — experimental low-latency display path.
//
// AVSampleBufferDisplayLayer hides decode and presentation scheduling and is
// suspected of buffering ~1 extra frame (moonlight-qt ships a Metal path for
// the same reason). Here the receiver decodes explicitly with
// VTDecompressionSession and hands us NV12 pixel buffers; we convert YUV→RGB
// in a fragment shader and present immediately. The drawable's presented
// handler reports when the frame actually hit the glass — the only true
// "capture→photon" measurement point available on iOS.
//
// Pacing: render() never blocks the caller. Frames land in a single
// latest-wins slot and a dedicated queue drains it — if the GPU/vsync can't
// keep up we skip straight to the newest frame instead of queueing latency.

import Foundation
import Metal
import QuartzCore
import CoreVideo
import UIKit
import simd

final class MetalVideoRenderer {
    let metalLayer = CAMetalLayer()
    private let device: MTLDevice
    private let commandQueue: MTLCommandQueue
    private let pipeline: MTLRenderPipelineState
    private var textureCache: CVMetalTextureCache?

    private let renderQueue = DispatchQueue(label: "metal.render", qos: .userInteractive)
    private let lock = NSLock()
    private var pendingFrame: (buffer: CVPixelBuffer, captureMs: Double?, p3: Bool, arrived: CFTimeInterval)?
    /// Measurement knobs (launch arguments, tools/hz120/present-timing):
    /// `-metal8bit YES` draws into an 8-bit sRGB layer instead of the
    /// extended-range one P3 needs; `-metalDrawables 2` shrinks the queue.
    private let eightBit = UserDefaults.standard.bool(forKey: "metal8bit")
    private let drawables = UserDefaults.standard.integer(forKey: "metalDrawables")
    private var pixelFormat: MTLPixelFormat { eightBit ? .bgra8Unorm : .bgr10_xr }
    private let timing = PresentTiming()

    /// How frames reach the glass (launch argument `-metalPresent`):
    /// `direct` (default) is the original nextDrawable/present path;
    /// `displaylink` draws from a CAMetalDisplayLink on its own thread (iOS 17);
    /// `updatelink` draws from a UIUpdateLink with immediate presentation
    /// (iOS 18). The last two are experiments in presenting one refresh sooner.
    private enum Mode { case direct, displaylink, updatelink }
    private var mode = Mode.direct
    private var frameLatency = 1
    private var immediate = false
    private var lowLatencyEvents = false
    /// Suffix for the timing label, empty on the direct path.
    private var modeLabel = ""
    /// Direct mode: wait for a free drawable first, then draw the newest
    /// decoded frame. The old order took the frame, then waited (up to a
    /// refresh at 120 frames/s, ProRes run 2026-12-02), drawing a frame that
    /// newer ones had already replaced. `-metalLatestAfterWait NO` restores
    /// the old order for comparison.
    private let latestAfterWait = UserDefaults.standard.object(forKey: "metalLatestAfterWait") as? Bool ?? true
    private var linkDriver: AnyObject?      // MetalDisplayLinkDriver (iOS 17)
    private var updateLink: AnyObject?      // UIUpdateLink (iOS 18)
    private var loggedLowLatency = false
    /// The layer's colour space: Display P3 while the stream is P3 (the Mac
    /// made its display and capture P3 for this receiver), else sRGB. The
    /// shader writes the stream's values unchanged, so the layer's space is
    /// what makes them exact on the P3 panel (tools/hz120/colour).
    private var layerIsP3: Bool?
    /// Linear Display P3 → linear sRGB (both D65), or identity for an sRGB
    /// stream. Columns, as Metal's float3x3 expects.
    private var toSRGB = matrix_identity_float3x3
    private static let p3ToSRGB = simd_float3x3(columns: (
        SIMD3<Float>(1.2249401, -0.0420569, -0.0196376),
        SIMD3<Float>(-0.2249404, 1.0420571, -0.0786361),
        SIMD3<Float>(0, 0, 1.0982735)))

    /// Draws a Display P3 stream exactly: converted in the shader into the
    /// float layer's extended linear sRGB, which every supported iOS shows.
    static var presentsDisplayP3: Bool { true }

    /// presentedTime (CACurrentMediaTime base) + the capture timestamp that
    /// was threaded through render(_:captureMs:).
    var onPresented: ((_ presentedTime: CFTimeInterval, _ captureMs: Double?) -> Void)?

    init?() {
        guard let device = MTLCreateSystemDefaultDevice(),
              let queue = device.makeCommandQueue() else { return nil }
        self.device = device
        self.commandQueue = queue

        // Fullscreen quad sampling NV12 (BT.709 video range) — compiled from
        // source so the project needs no .metal build phase.
        let source = """
        #include <metal_stdlib>
        using namespace metal;
        struct VOut { float4 pos [[position]]; float2 uv; };
        vertex VOut vmain(uint vid [[vertex_id]]) {
            float2 p[4] = { float2(-1,-1), float2(1,-1), float2(-1,1), float2(1,1) };
            VOut o;
            o.pos = float4(p[vid], 0, 1);
            o.uv = float2((p[vid].x + 1.0) * 0.5, (1.0 - p[vid].y) * 0.5);
            return o;
        }
        fragment float4 fmain(VOut in [[stage_in]],
                              texture2d<float> texY [[texture(0)]],
                              texture2d<float> texCbCr [[texture(1)]],
                              constant float3x3 &toSRGB [[buffer(0)]]) {
            constexpr sampler s(filter::linear);
            float y = texY.sample(s, in.uv).r;
            float2 cbcr = texCbCr.sample(s, in.uv).rg;
            float yn = 1.1644 * (y - 0.0627);
            float cb = cbcr.x - 0.5;
            float cr = cbcr.y - 0.5;
            float3 rgb = saturate(float3(yn + 1.7927 * cr,
                                         yn - 0.2133 * cb - 0.5329 * cr,
                                         yn + 2.1124 * cb));
            // The stream carries sRGB-curve values (sRGB or Display P3); the
            // float drawable is linear, so decode the curve here. The layer's
            // colour space says which primaries these linear values are in.
            float3 lin = select(pow((rgb + 0.055) / 1.055, 2.4), rgb / 12.92, rgb <= 0.04045);
            // The drawable is bgr10_xr: extended-range sRGB, the iOS wide-colour
            // format. A P3 stream is converted to linear sRGB, where colours
            // outside sRGB go below 0 or above 1, then re-encoded with the
            // sRGB curve, sign kept. iOS shows -0.75...1.25 on a P3 panel.
            float3 linSRGB = toSRGB * lin;
            float3 mag = abs(linSRGB);
            float3 enc = select(1.055 * pow(mag, 1.0 / 2.4) - 0.055, mag * 12.92, mag <= 0.0031308);
            return float4(sign(linSRGB) * enc, 1.0);
        }
        """
        let lib: MTLLibrary
        do { lib = try device.makeLibrary(source: source, options: nil) }
        catch { Log.info("Metal shader compile failed: \(error)"); return nil }
        guard let vfn = lib.makeFunction(name: "vmain"),
              let ffn = lib.makeFunction(name: "fmain") else {
            Log.info("Metal shader functions missing")
            return nil
        }
        let desc = MTLRenderPipelineDescriptor()
        desc.vertexFunction = vfn
        desc.fragmentFunction = ffn
        // bgr10_xr, extended-range sRGB: iOS clamped an 8-bit drawable and a
        // float one to the sRGB gamut whatever colour space they were tagged
        // with (measured, tools/hz120/colour); this format carries wide colour.
        desc.colorAttachments[0].pixelFormat =
            UserDefaults.standard.bool(forKey: "metal8bit") ? .bgra8Unorm : .bgr10_xr
        do { pipeline = try device.makeRenderPipelineState(descriptor: desc) }
        catch { Log.info("Metal pipeline failed: \(error)"); return nil }

        metalLayer.device = device
        metalLayer.pixelFormat = pixelFormat
        // Without this opt-in iOS clamped the extended-range values to 0...1 on
        // composite, so P3 red still showed as sRGB red (tools/hz120/colour).
        if #available(iOS 16.0, *) { metalLayer.wantsExtendedDynamicRangeContent = !eightBit }
        metalLayer.framebufferOnly = true
        metalLayer.isOpaque = true
        // Best measured config (photon p50 ~58ms): 3 drawables, plain
        // present. 2 drawables measured WORSE (~88ms — background presents
        // slip transactions), and presentsWithTransaction broke presented
        // handlers on a runloop-less queue. The system video layer still
        // beats all of these on iOS (dedicated video compositor plane),
        // which is why this renderer is opt-in.
        metalLayer.maximumDrawableCount = (2...3).contains(drawables) ? drawables : 3
        if eightBit || drawables != 0 {
            Log.info("metal layer: \(eightBit ? "bgra8" : "bgr10_xr") drawables \(metalLayer.maximumDrawableCount)")
        }
        CVMetalTextureCacheCreate(nil, nil, device, nil, &textureCache)

        let defaults = UserDefaults.standard
        let requested = defaults.string(forKey: "metalPresent") ?? "direct"
        let latency = defaults.integer(forKey: "metalFrameLatency")
        frameLatency = latency == 2 ? 2 : 1
        switch requested {
        case "displaylink":
            if #available(iOS 17.0, *) {
                mode = .displaylink
                modeLabel = " displaylink L\(frameLatency)"
                linkDriver = MetalDisplayLinkDriver(renderer: self, layer: metalLayer, latency: frameLatency)
            } else {
                Log.info("metal present: displaylink needs iOS 17, using direct")
            }
        case "updatelink":
            if #available(iOS 18.0, *) {
                mode = .updatelink
                immediate = true
                lowLatencyEvents = defaults.bool(forKey: "pencilLowLatency")
                modeLabel = " updatelink" + (lowLatencyEvents ? " lowLatencyEvents" : "")
                // The layer's contents must change inside the UI update's
                // transaction for the frame to be part of it.
                metalLayer.presentsWithTransaction = true
            } else {
                Log.info("metal present: updatelink needs iOS 18, using direct")
            }
        case "direct":
            break
        default:
            Log.info("metal present: unknown mode \(requested), using direct")
        }
        if mode == .direct, latestAfterWait { modeLabel = " latest-after-wait" }
        switch mode {
        case .direct: Log.info("metal present: direct" + (latestAfterWait ? ", newest frame after the drawable wait" : ", frame before the drawable wait"))
        case .displaylink: Log.info("metal present: displaylink latency \(frameLatency)")
        case .updatelink:
            Log.info("metal present: updatelink" + (immediate ? " immediate" : "")
                + (lowLatencyEvents ? " lowLatencyEvents" : ""))
        }
    }

    /// Updatelink mode needs the video view to hang its UIUpdateLink on; the
    /// other modes ignore this. Call on the main thread once the layer is added.
    func attach(to view: UIView) {
        guard mode == .updatelink, updateLink == nil else { return }
        if #available(iOS 18.0, *) {
            let link = UIUpdateLink(view: view)
            // The action goes on first: UIKit traps ("UIUpdateLink without
            // associated phase actions can't request continuous updates")
            // when continuous updates are requested on a link with none.
            link.addAction(to: .beforeCATransactionCommit) { [weak self] link, info in
                guard let self else { return }
                if self.lowLatencyEvents, !self.loggedLowLatency {
                    self.loggedLowLatency = true
                    Log.info("metal present: low latency event dispatch confirmed \(info.isLowLatencyEventDispatchConfirmed)")
                }
                self.drawLatest(drawable: nil)
            }
            link.wantsImmediatePresentation = immediate
            link.requiresContinuousUpdates = true
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 120, maximum: 120, preferred: 120)
            if lowLatencyEvents { link.wantsLowLatencyEventDispatch = true }
            // Per a forum report the link does nothing until enabled explicitly.
            link.isEnabled = true
            updateLink = link
        }
    }

    deinit {
        if #available(iOS 17.0, *) { (linkDriver as? MetalDisplayLinkDriver)?.stop() }
    }

    /// Called on the receiver's queue — returns immediately.
    func render(_ pixelBuffer: CVPixelBuffer, captureMs: Double?, p3: Bool = false) {
        lock.lock()
        let hadPending = pendingFrame != nil
        pendingFrame = (pixelBuffer, captureMs, p3, CACurrentMediaTime())
        lock.unlock()
        if hadPending { timing.noteReplaced() }
        // The link modes draw from their own callback and only need the slot.
        guard mode == .direct else { return }
        // A pending frame means a drain is already queued and will pick up
        // the newer buffer we just stored.
        if !hadPending {
            renderQueue.async { [weak self] in self?.drainPending() }
        }
    }

    private func drainPending() {
        if latestAfterWait {
            drainNewestAfterWait()
            return
        }
        lock.lock()
        let frame = pendingFrame
        pendingFrame = nil
        lock.unlock()
        guard let frame else { return }
        setLayerColour(p3: frame.p3)
        draw(frame.buffer, captureMs: frame.captureMs, arrived: frame.arrived)
    }

    /// Wait for a drawable with the frame still in the slot, so frames that
    /// arrive meanwhile replace it, then draw whatever is newest. While this
    /// waits, `render` sees a pending frame and queues no second drain.
    private func drainNewestAfterWait() {
        lock.lock()
        let peek = pendingFrame
        lock.unlock()
        guard let peek else { return }
        let size = CGSize(width: CVPixelBufferGetWidth(peek.buffer), height: CVPixelBufferGetHeight(peek.buffer))
        if metalLayer.drawableSize != size { metalLayer.drawableSize = size }
        let waitStarted = CACurrentMediaTime()
        let drawable = metalLayer.nextDrawable()
        let gotDrawable = CACurrentMediaTime()
        lock.lock()
        let frame = pendingFrame
        pendingFrame = nil
        lock.unlock()
        // No drawable (nextDrawable timed out): the frame is dropped, as in
        // the old order, and the emptied slot lets the next frame start a
        // new drain instead of waiting behind this one forever.
        guard let frame, let drawable else { return }
        setLayerColour(p3: frame.p3)
        draw(frame.buffer, captureMs: frame.captureMs, arrived: frame.arrived,
             linkDrawable: drawable, waitStarted: waitStarted, gotDrawableAt: gotDrawable)
    }

    /// Link modes: draw the newest stored frame, or nothing if none arrived
    /// since the last callback. `drawable` is the link's own drawable, nil for
    /// the update link (which asks the layer).
    fileprivate func drawLatest(drawable: CAMetalDrawable?) {
        lock.lock()
        let frame = pendingFrame
        // A drawable made before a resolution change keeps the old size; leave
        // the frame pending and draw it into the next, correctly sized one.
        if let frame, let drawable,
           drawable.texture.width != CVPixelBufferGetWidth(frame.buffer)
            || drawable.texture.height != CVPixelBufferGetHeight(frame.buffer) {
            lock.unlock()
            metalLayer.drawableSize = CGSize(width: CVPixelBufferGetWidth(frame.buffer),
                                             height: CVPixelBufferGetHeight(frame.buffer))
            return
        }
        pendingFrame = nil
        lock.unlock()
        guard let frame else { return }
        setLayerColour(p3: frame.p3)
        draw(frame.buffer, captureMs: frame.captureMs, arrived: frame.arrived, linkDrawable: drawable)
    }

    private func setLayerColour(p3: Bool) {
        guard layerIsP3 != p3 else { return }
        layerIsP3 = p3
        // Tagging the layer's colorspace as Display P3 had no effect (P3 red
        // still showed as sRGB red, measured with tools/hz120/colour), so the
        // shader converts P3 into the drawable's extended-range sRGB instead.
        toSRGB = p3 ? Self.p3ToSRGB : matrix_identity_float3x3
        Log.info("metal layer colour: \(p3 ? "Display P3" : "sRGB")")
    }

    private func draw(_ pixelBuffer: CVPixelBuffer, captureMs: Double?, arrived: CFTimeInterval,
                      linkDrawable: CAMetalDrawable? = nil,
                      waitStarted: CFTimeInterval? = nil, gotDrawableAt: CFTimeInterval? = nil) {
        // With the drawable already in hand (link modes, latest-after-wait),
        // `started`/`gotDrawable` are when the wait began and ended, so the
        // timing breakdown still shows it. A frame that arrived during the
        // wait gets a negative queue hop; arrival → glass stays exact.
        let started = waitStarted ?? CACurrentMediaTime()
        let w = CVPixelBufferGetWidth(pixelBuffer)
        let h = CVPixelBufferGetHeight(pixelBuffer)
        if metalLayer.drawableSize != CGSize(width: w, height: h) {
            metalLayer.drawableSize = CGSize(width: w, height: h)
        }

        guard let cache = textureCache else { return }
        var cvY: CVMetalTexture?
        var cvCbCr: CVMetalTexture?
        CVMetalTextureCacheCreateTextureFromImage(
            nil, cache, pixelBuffer, nil, .r8Unorm, w, h, 0, &cvY)
        CVMetalTextureCacheCreateTextureFromImage(
            nil, cache, pixelBuffer, nil, .rg8Unorm, w / 2, h / 2, 1, &cvCbCr)
        guard let cvY, let cvCbCr,
              let texY = CVMetalTextureGetTexture(cvY),
              let texCbCr = CVMetalTextureGetTexture(cvCbCr) else { return }

        guard let drawable = linkDrawable ?? metalLayer.nextDrawable(),
              let cmd = commandQueue.makeCommandBuffer() else { return }
        let gotDrawable = gotDrawableAt ?? CACurrentMediaTime()
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = drawable.texture
        pass.colorAttachments[0].loadAction = .dontCare
        pass.colorAttachments[0].storeAction = .store
        guard let encoder = cmd.makeRenderCommandEncoder(descriptor: pass) else { return }
        encoder.setRenderPipelineState(pipeline)
        encoder.setFragmentTexture(texY, index: 0)
        encoder.setFragmentTexture(texCbCr, index: 1)
        encoder.setFragmentBytes(&toSRGB, length: MemoryLayout<simd_float3x3>.stride, index: 0)
        encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        encoder.endEncoding()

        let committed = CACurrentMediaTime()   // the commit follows directly
        // CAMetalDrawable's presented handler is device-only; the Simulator
        // SDK omits it. The handler only feeds the experimental Metal path's
        // glass-time telemetry, so skipping it in the Simulator is harmless.
        #if !targetEnvironment(simulator)
        let label = eightBit ? "bgra8" : "bgr10_xr"
        let count = metalLayer.maximumDrawableCount
        let fullLabel = "\(label) drawables \(count)\(modeLabel)"
        timing.noteSubmitted(label: fullLabel)
        drawable.addPresentedHandler { [weak self] d in
            self?.onPresented?(d.presentedTime, captureMs)
            self?.timing.record(arrived: arrived, started: started, gotDrawable: gotDrawable,
                                committed: committed, presented: d.presentedTime,
                                label: fullLabel)
        }
        #endif
        // Keep the source textures alive until the GPU is done with them.
        cmd.addCompletedHandler { _ in _ = cvY; _ = cvCbCr }
        if mode == .updatelink {
            // Apple's pattern for transaction-synchronised Metal: present only
            // once the GPU work is scheduled, inside the UI update's transaction.
            cmd.commit()
            cmd.waitUntilScheduled()
            drawable.present()
        } else {
            // present(at:) and present(afterMinimumDuration:) assert under
            // CAMetalDisplayLink, so this is plain present in every other mode.
            cmd.present(drawable)
            cmd.commit()
        }
    }
}

/// Owns the CAMetalDisplayLink and the thread whose run loop it lives on, so
/// UI work on the main thread can't delay the callback.
@available(iOS 17.0, *)
private final class MetalDisplayLinkDriver: NSObject, CAMetalDisplayLinkDelegate {
    private weak var renderer: MetalVideoRenderer?
    private let link: CAMetalDisplayLink
    private var thread: Thread?

    init(renderer: MetalVideoRenderer, layer: CAMetalLayer, latency: Int) {
        self.renderer = renderer
        link = CAMetalDisplayLink(metalLayer: layer)
        super.init()
        link.delegate = self
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 120, maximum: 120, preferred: 120)
        link.preferredFrameLatency = Float(latency)
        link.isPaused = false
        let link = self.link
        let t = Thread {
            link.add(to: .current, forMode: .default)
            while !Thread.current.isCancelled
                    && RunLoop.current.run(mode: .default, before: .distantFuture) {}
        }
        t.name = "metal.displaylink"
        t.qualityOfService = .userInteractive
        thread = t
        t.start()
    }

    func stop() {
        link.invalidate()
        thread?.cancel()
    }

    func metalDisplayLink(_ link: CAMetalDisplayLink, needsUpdate update: CAMetalDisplayLink.Update) {
        renderer?.drawLatest(drawable: update.drawable)
    }
}

/// Splits decoded→glass into its parts and logs medians every 5 s, for
/// tools/hz120/measure.sh: the hop onto the render queue, the wait for a free
/// drawable, and commit→glass (iOS compositing plus the wait for a refresh).
private final class PresentTiming {
    private let lock = NSLock()
    private var hop: [Double] = [], wait: [Double] = [], glass: [Double] = [], total: [Double] = []
    private var replaced = 0, notShown = 0, submitted = 0, callbacks = 0
    private var windowStart = CACurrentMediaTime()

    func noteReplaced() { lock.lock(); replaced += 1; lock.unlock() }

    /// Called at commit. A handler that never fires would leave record() silent,
    /// so the window check lives here too.
    func noteSubmitted(label: String) {
        lock.lock(); defer { lock.unlock() }
        submitted += 1
        let now = CACurrentMediaTime()
        if now - windowStart >= 5, callbacks == 0 {
            Log.info("present timing (\(label)): no presented callbacks")
            submitted = 0
            windowStart = now
        }
    }

    func record(arrived: CFTimeInterval, started: CFTimeInterval, gotDrawable: CFTimeInterval,
                committed: CFTimeInterval, presented: CFTimeInterval, label: String) {
        lock.lock(); defer { lock.unlock() }
        callbacks += 1
        if presented > 0 {
            total.append((presented - arrived) * 1000)
            hop.append((started - arrived) * 1000)
            wait.append((gotDrawable - started) * 1000)
            glass.append((presented - committed) * 1000)
        } else {
            notShown += 1
        }
        let now = CACurrentMediaTime()
        guard now - windowStart >= 5, !glass.isEmpty else { return }
        func p(_ v: [Double], _ q: Double) -> String {
            String(format: "%.1f", v.sorted()[min(v.count - 1, Int(Double(v.count) * q))])
        }
        Log.info("present timing (\(label)): frames \(glass.count), queue hop p50 \(p(hop, 0.5)) ms, "
            + "drawable wait p50 \(p(wait, 0.5)) p95 \(p(wait, 0.95)) ms, "
            + "commit→glass p50 \(p(glass, 0.5)) p95 \(p(glass, 0.95)) ms, "
            + "arrival→glass p50 \(p(total, 0.5)) p95 \(p(total, 0.95)) ms, "
            + "replaced \(replaced), not shown \(notShown)")
        hop.removeAll(keepingCapacity: true); wait.removeAll(keepingCapacity: true)
        glass.removeAll(keepingCapacity: true); total.removeAll(keepingCapacity: true)
        replaced = 0; notShown = 0; submitted = 0; callbacks = 0
        windowStart = now
    }
}
