import CoreGraphics

/// The Mac receiver's announced panel geometry (`hello.panel` and legacy
/// fields), AppKit-free so notch-area mode, scaled display modes, rotation
/// and non-Retina panels are unit tested.
struct MacReceiverPanelGeometry: Equatable {
    let pixelsWide: Int
    let pixelsHigh: Int
    let scale: Double
    let pointsWide: Int
    let pointsHigh: Int
    let legacyPixelsWide: Int
    let legacyPixelsHigh: Int
    let legacyScale: Double

    /// - Parameters:
    ///   - frameSize: Primary screen bounds in points (`NSScreen.frame.size`).
    ///   - safeAreaTopInset: Top notch/menu-bar inset in points
    ///     (`NSScreen.safeAreaInsets.top`; 0 on non-notched displays).
    ///   - backingScaleFactor: Current screen backing scale (`1` or `2`).
    ///   - nativePixels: Panel's physical pixel dimensions in any orientation,
    ///     or nil to derive from `frameSize * backingScaleFactor`.
    ///   - useNotchArea: When true, the borderless edge-to-edge window covers
    ///     the strip beside the camera, so `safeAreaTopInset` is not subtracted.
    init(frameSize: CGSize, safeAreaTopInset: CGFloat, backingScaleFactor: CGFloat,
         nativePixels: (width: Int, height: Int)?, useNotchArea: Bool) {
        let legacyScale = max(backingScaleFactor, 2)
        let inset = useNotchArea ? 0 : max(0, safeAreaTopInset)
        let height = max(0, frameSize.height - inset)
        let portrait = frameSize.height > frameSize.width
        let native = nativePixels ?? (
            width: Int(frameSize.width * backingScaleFactor),
            height: Int(frameSize.height * backingScaleFactor)
        )
        // A rotated display reports a rotated frame; orient the native mode
        // like it.
        let long = max(native.width, native.height)
        let short = min(native.width, native.height)
        let nativeWide = portrait ? short : long
        let nativeHigh = portrait ? long : short
        let strip = frameSize.height > 0
            ? Int((inset * CGFloat(nativeHigh) / frameSize.height).rounded()) : 0
        self.pixelsWide = nativeWide
        self.pixelsHigh = max(0, nativeHigh - strip)
        self.scale = Double(backingScaleFactor)
        self.pointsWide = Int(frameSize.width)
        self.pointsHigh = Int(height)
        self.legacyPixelsWide = Int(frameSize.width * legacyScale)
        self.legacyPixelsHigh = Int(height * legacyScale)
        self.legacyScale = Double(legacyScale)
    }
}
