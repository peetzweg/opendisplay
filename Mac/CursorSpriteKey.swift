import AppKit

/// A cheap value that changes when the cursor sprite changes, so the 30Hz
/// sprite poll can tell "same cursor as last tick" without serializing it.
///
/// The poll used to hash `image.tiffRepresentation`. A system cursor carries
/// up to four representations (the arrow: 28x40 up to 280x400), so that was a
/// ~580 KB TIFF encode plus a hash of the result on the main thread, per tick
/// and per connected device, to learn that nothing changed (#77).
///
/// The key reads pixels in place instead: the raw bytes of the smallest
/// representation, plus the dimensions of every representation and the image
/// size. The representations are the same artwork at different scales, so a
/// change in one shows in the smallest.
enum CursorSpriteKey {
    /// nil when the image is not made of plain bitmap representations; the
    /// caller then falls back to hashing the TIFF.
    static func make(for image: NSImage) -> Int? {
        let representations = image.representations
        guard !representations.isEmpty else { return nil }
        var hasher = Hasher()
        hasher.combine(image.size.width)
        hasher.combine(image.size.height)
        var smallest: NSBitmapImageRep?
        for representation in representations {
            guard let bitmap = representation as? NSBitmapImageRep else { return nil }
            hasher.combine(bitmap.pixelsWide)
            hasher.combine(bitmap.pixelsHigh)
            hasher.combine(bitmap.size.width)
            hasher.combine(bitmap.size.height)
            if let current = smallest,
               current.pixelsWide * current.pixelsHigh <= bitmap.pixelsWide * bitmap.pixelsHigh {
                continue
            }
            smallest = bitmap
        }
        guard let smallest, combinePixels(of: smallest, into: &hasher) else { return nil }
        return hasher.finalize()
    }

    /// Hashes each row up to its last pixel. Bytes past it are row padding
    /// whose content is not defined, and hashing them could make the key of an
    /// unchanged cursor differ from tick to tick.
    private static func combinePixels(of bitmap: NSBitmapImageRep, into hasher: inout Hasher) -> Bool {
        guard !bitmap.isPlanar, let pixels = bitmap.bitmapData else { return false }
        let rowBytes = (bitmap.pixelsWide * bitmap.bitsPerPixel + 7) / 8
        guard rowBytes > 0, rowBytes <= bitmap.bytesPerRow, bitmap.pixelsHigh > 0 else { return false }
        hasher.combine(bitmap.bitsPerPixel)
        for row in 0..<bitmap.pixelsHigh {
            hasher.combine(bytes: UnsafeRawBufferPointer(
                start: pixels + row * bitmap.bytesPerRow, count: rowBytes))
        }
        return true
    }
}
