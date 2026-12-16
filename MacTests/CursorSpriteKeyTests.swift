import AppKit
import XCTest

/// #77: the sprite poll decides "same cursor as last tick" from this key
/// instead of a TIFF of the whole image. The key has to move whenever the
/// sprite does, and stay put when it does not.
final class CursorSpriteKeyTests: XCTestCase {
    /// An RGBA bitmap whose bytes come from `fill(byteInRow, row)`.
    /// `bytesPerRow` 0 lets AppKit pick; a larger value leaves row padding.
    private func bitmap(_ wide: Int, _ high: Int, bytesPerRow: Int = 0,
                        padding: UInt8 = 0,
                        fill: (Int, Int) -> UInt8 = { UInt8(truncatingIfNeeded: $0 &* 7 &+ $1 &* 13) }) -> NSBitmapImageRep {
        let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: wide, pixelsHigh: high,
            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: bytesPerRow, bitsPerPixel: 32)!
        let data = rep.bitmapData!
        for row in 0..<high {
            for byte in 0..<rep.bytesPerRow {
                data[row * rep.bytesPerRow + byte] = byte < wide * 4 ? fill(byte, row) : padding
            }
        }
        return rep
    }

    private func image(_ representations: [NSBitmapImageRep], size: NSSize? = nil) -> NSImage {
        let image = NSImage(size: size ?? representations[0].size)
        representations.forEach(image.addRepresentation)
        return image
    }

    /// `NSCursor.currentSystem` hands out a new object on every call, so the
    /// key must depend on the content alone.
    func testSameSpriteBuiltTwiceHasTheSameKey() {
        let first = CursorSpriteKey.make(for: image([bitmap(8, 8), bitmap(16, 16)]))
        let second = CursorSpriteKey.make(for: image([bitmap(8, 8), bitmap(16, 16)]))

        XCTAssertNotNil(first)
        XCTAssertEqual(first, second)
    }

    func testOneChangedPixelChangesTheKey() {
        let arrow = image([bitmap(8, 8), bitmap(16, 16)])
        let other = image([bitmap(8, 8) { byte, row in byte == 5 && row == 3 ? 255 : 0 },
                           bitmap(16, 16)])
        let blank = image([bitmap(8, 8) { _, _ in 0 }, bitmap(16, 16)])

        XCTAssertNotEqual(CursorSpriteKey.make(for: arrow), CursorSpriteKey.make(for: other))
        XCTAssertNotEqual(CursorSpriteKey.make(for: other), CursorSpriteKey.make(for: blank))
    }

    /// The pixels read are the smallest representation's, wherever it sits.
    func testSmallestRepresentationIsReadWhateverTheOrder() {
        let changed: (Int, Int) -> UInt8 = { byte, _ in UInt8(truncatingIfNeeded: byte) }

        XCTAssertNotEqual(CursorSpriteKey.make(for: image([bitmap(16, 16), bitmap(8, 8)])),
                          CursorSpriteKey.make(for: image([bitmap(16, 16), bitmap(8, 8, fill: changed)])))
    }

    func testRepresentationDimensionsAreInTheKey() {
        XCTAssertNotEqual(CursorSpriteKey.make(for: image([bitmap(8, 8), bitmap(16, 16)])),
                          CursorSpriteKey.make(for: image([bitmap(8, 8), bitmap(32, 32)])))
        XCTAssertNotEqual(CursorSpriteKey.make(for: image([bitmap(8, 8), bitmap(16, 16)])),
                          CursorSpriteKey.make(for: image([bitmap(8, 8)])))
    }

    /// The sprite message carries the image size in points; a size change
    /// with identical pixels still has to re-send.
    func testImageSizeIsInTheKey() {
        XCTAssertNotEqual(CursorSpriteKey.make(for: image([bitmap(8, 8)], size: NSSize(width: 8, height: 8))),
                          CursorSpriteKey.make(for: image([bitmap(8, 8)], size: NSSize(width: 16, height: 16))))
    }

    /// Row padding is not pixel data and its content is not defined. Were it
    /// hashed, an unchanged cursor could look new on every tick and the
    /// sprite would be re-sent at 30Hz.
    func testRowPaddingDoesNotChangeTheKey() {
        let tight = bitmap(3, 2)
        let padded = bitmap(3, 2, bytesPerRow: 16, padding: 0)
        let paddedOtherwise = bitmap(3, 2, bytesPerRow: 16, padding: 0xAB)
        XCTAssertEqual(padded.bytesPerRow, 16)

        XCTAssertEqual(CursorSpriteKey.make(for: image([padded])),
                       CursorSpriteKey.make(for: image([paddedOtherwise])))
        XCTAssertEqual(CursorSpriteKey.make(for: image([tight])),
                       CursorSpriteKey.make(for: image([padded])))
    }

    /// No key means the caller keeps hashing the TIFF, as before.
    func testImageThatIsNotPlainBitmapsHasNoKey() {
        XCTAssertNil(CursorSpriteKey.make(for: NSImage(size: NSSize(width: 8, height: 8))))

        let drawn = NSImage(size: NSSize(width: 8, height: 8))
        drawn.addRepresentation(NSCustomImageRep(size: drawn.size, flipped: false) { _ in true })
        XCTAssertNil(CursorSpriteKey.make(for: drawn))

        let mixed = image([bitmap(8, 8)])
        mixed.addRepresentation(NSCustomImageRep(size: mixed.size, flipped: false) { _ in true })
        XCTAssertNil(CursorSpriteKey.make(for: mixed))
    }
}
