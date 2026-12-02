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
import simd

final class MetalVideoRenderer {
    let metalLayer = CAMetalLayer()
    private let device: MTLDevice
    private let commandQueue: MTLCommandQueue
    private let pipeline: MTLRenderPipelineState
    private var textureCache: CVMetalTextureCache?

    private let renderQueue = DispatchQueue(label: "metal.render", qos: .userInteractive)
    private let lock = NSLock()
    private var pendingFrame: (buffer: CVPixelBuffer, captureMs: Double?, p3: Bool)?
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
        desc.colorAttachments[0].pixelFormat = .bgr10_xr
        do { pipeline = try device.makeRenderPipelineState(descriptor: desc) }
        catch { Log.info("Metal pipeline failed: \(error)"); return nil }

        metalLayer.device = device
        metalLayer.pixelFormat = .bgr10_xr
        // Without this opt-in iOS clamped the extended-range values to 0...1 on
        // composite, so P3 red still showed as sRGB red (tools/hz120/colour).
        if #available(iOS 16.0, *) { metalLayer.wantsExtendedDynamicRangeContent = true }
        metalLayer.framebufferOnly = true
        metalLayer.isOpaque = true
        // Best measured config (photon p50 ~58ms): 3 drawables, plain
        // present. 2 drawables measured WORSE (~88ms — background presents
        // slip transactions), and presentsWithTransaction broke presented
        // handlers on a runloop-less queue. The system video layer still
        // beats all of these on iOS (dedicated video compositor plane),
        // which is why this renderer is opt-in.
        metalLayer.maximumDrawableCount = 3
        CVMetalTextureCacheCreate(nil, nil, device, nil, &textureCache)
    }

    /// Called on the receiver's queue — returns immediately.
    func render(_ pixelBuffer: CVPixelBuffer, captureMs: Double?, p3: Bool = false) {
        lock.lock()
        let hadPending = pendingFrame != nil
        pendingFrame = (pixelBuffer, captureMs, p3)
        lock.unlock()
        // A pending frame means a drain is already queued and will pick up
        // the newer buffer we just stored.
        if !hadPending {
            renderQueue.async { [weak self] in self?.drainPending() }
        }
    }

    private func drainPending() {
        lock.lock()
        let frame = pendingFrame
        pendingFrame = nil
        lock.unlock()
        guard let frame else { return }
        setLayerColour(p3: frame.p3)
        draw(frame.buffer, captureMs: frame.captureMs)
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

    private func draw(_ pixelBuffer: CVPixelBuffer, captureMs: Double?) {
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

        guard let drawable = metalLayer.nextDrawable(),
              let cmd = commandQueue.makeCommandBuffer() else { return }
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

        // CAMetalDrawable's presented handler is device-only; the Simulator
        // SDK omits it. The handler only feeds the experimental Metal path's
        // glass-time telemetry, so skipping it in the Simulator is harmless.
        #if !targetEnvironment(simulator)
        drawable.addPresentedHandler { [weak self] d in
            self?.onPresented?(d.presentedTime, captureMs)
        }
        #endif
        // Keep the source textures alive until the GPU is done with them.
        cmd.addCompletedHandler { _ in _ = cvY; _ = cvCbCr }
        cmd.present(drawable)
        cmd.commit()
    }
}
