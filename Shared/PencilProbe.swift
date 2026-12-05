import CoreVideo
import Foundation
import QuartzCore

/// The Pencil-to-glass latency probe's contract between the iPad and the Mac.
/// Debug tooling only (`tools/hz120/pencil-probe.sh`); nothing here runs
/// unless the probe is switched on with a launch argument on both ends.
///
/// The loop:
/// 1. The iPad tags each Pencil sample it sends with a 16-bit id
///    (`PencilProbe.idKey`) and keeps the time it sent it.
/// 2. The Mac posts the sample's CGEvent with the id in
///    `CGEventField.eventSourceUserData`.
/// 3. The probe canvas on the virtual display (`Mac/PencilProbeWindow.swift`)
///    draws the stroke and a barcode of the newest id it received.
/// 4. The iPad reads the barcode out of each decoded frame and, when that frame
///    reaches the glass, credits every id up to the one shown with
///    `presentedTime - sentTime`. Both times are on the iPad's clock.
enum PencilProbe {
    // MARK: Wire

    /// Pencil and proximity messages: the sample's 16-bit probe id (1...65535).
    static let idKey = "probe"
    /// Pencil and proximity messages: true when the iPad generated the sample
    /// itself. The Mac drops these unless its probe canvas is on screen, so a
    /// probe started against an everyday session never draws into a real app.
    static let syntheticKey = "synthetic"

    /// The launch argument (UserDefaults key) on both ends.
    /// Mac: `-pencilProbe YES` shows the canvas.
    /// iPad: `-pencilProbe synthetic` generates strokes; `-pencilProbe real`
    /// only tags the user's own Pencil samples.
    static let defaultsKey = "pencilProbe"

    /// iPad, `-pencilProbe real` only: `-pencilProbePredictAlternate YES` makes
    /// Pencil prediction alternate per stroke (on, off, on, ...), overriding the
    /// "Predict Pencil strokes" setting, and splits the latency stats by it.
    /// Per-stroke alternation means the same hand draws both halves.
    static let predictAlternateKey = "pencilProbePredictAlternate"
    static var predictAlternates: Bool {
        let d = UserDefaults.standard
        return d.string(forKey: defaultsKey)?.lowercased() == "real" && d.bool(forKey: predictAlternateKey)
    }

    // MARK: Barcode

    /// The barcode is a row of square-ish blocks across the middle of the
    /// display, in normalised coordinates (0...1, origin top-left, as the
    /// video and the Pencil wire use). The row is centred vertically, so a
    /// flipped (y-up) view draws it in the same place.
    ///
    /// Layout, left to right: a white start block, a black start block, the
    /// 16 id bits (most significant first), then the same 16 bits inverted.
    /// White is 1. The inverted copy rejects a frame caught mid-change or
    /// smeared by the encoder: every bit must read as the opposite of its twin.
    static let idBits = 16
    static let blockCount = 2 + 2 * idBits            // 34
    static let barcodeLeft = 0.05
    static let blockWidth = 0.025                      // 34 blocks span 0.05...0.90
    static let blockHeight = 0.04
    static let barcodeCenterY = 0.5

    /// The stroke area the synthetic generator draws in, kept clear of the
    /// barcode row: a circle centred at (0.72, 0.28) with radius 0.12.
    static let strokeCenter = (x: 0.72, y: 0.28)
    static let strokeRadius = 0.12

    /// Normalised rectangle of block `index` (x, y = top-left corner).
    static func blockRect(_ index: Int) -> (x: Double, y: Double, width: Double, height: Double) {
        (barcodeLeft + Double(index) * blockWidth,
         barcodeCenterY - blockHeight / 2,
         blockWidth, blockHeight)
    }

    /// Colours of all `blockCount` blocks for `id`; true = white.
    static func blocks(for id: UInt16) -> [Bool] {
        var out = [true, false]
        let bits = (0..<idBits).map { (id >> UInt16(idBits - 1 - $0)) & 1 == 1 }
        out += bits
        out += bits.map { !$0 }
        return out
    }

    /// The id the canvas shows before any tagged sample arrives. Readable, so
    /// the iPad knows the canvas is up, but never sent: sample ids run
    /// 1...65535 and skip 0 when they wrap.
    static let readyID: UInt16 = 0

    /// Reads the id back from block colours, or nil if the start blocks or
    /// any bit/inverse pair disagree.
    static func id(fromBlocks blocks: [Bool]) -> UInt16? {
        guard blocks.count == blockCount, blocks[0], !blocks[1] else { return nil }
        var id: UInt16 = 0
        for i in 0..<idBits {
            let bit = blocks[2 + i]
            guard bit != blocks[2 + idBits + i] else { return nil }
            id = (id << 1) | (bit ? 1 : 0)
        }
        return id
    }

    /// Reads the barcode from a frame's luma, or approximate luma. Handles
    /// the 8-bit bi-planar 4:2:0 formats the receiver decodes to (`420v`/`420f`),
    /// 10-bit bi-planar 4:2:0 / 4:2:2 (`x420`/`xf20`/`x422`/`xf22`: 16-bit
    /// little-endian samples, value in the top 10 bits), 8-bit 4:2:2
    /// interleaved `2vuy` (Cb Y0 Cr Y1, luma at byte 2x+1) and 32-bit BGRA
    /// (luma = (R+G+B)/3). Each block is sampled as the mean of a 3x3 patch at
    /// its centre and compared with the middle of the format's black..white
    /// range (video range 16...235 / 64...940, full range 0...255 / 0...1023).
    /// Returns nil for any other format or an unreadable barcode.
    static func readID(from pixelBuffer: CVPixelBuffer) -> UInt16? {
        let format = CVPixelBufferGetPixelFormatType(pixelBuffer)
        guard CVPixelBufferLockBaseAddress(pixelBuffer, .readOnly) == kCVReturnSuccess else { return nil }
        defer { CVPixelBufferUnlockBaseAddress(pixelBuffer, .readOnly) }

        let width: Int
        let height: Int
        let stride: Int
        let base: UnsafeMutableRawPointer
        /// Sample at (x, y) in the format's own scale, and the on/off threshold in that scale.
        let sample: (UnsafeRawPointer, Int, Int, Int) -> Int
        let threshold: Int

        switch format {
        case kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
             kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
             kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
             kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
             kCVPixelFormatType_422YpCbCr10BiPlanarVideoRange,
             kCVPixelFormatType_422YpCbCr10BiPlanarFullRange:
            guard CVPixelBufferGetPlaneCount(pixelBuffer) >= 1,
                  let plane = CVPixelBufferGetBaseAddressOfPlane(pixelBuffer, 0) else { return nil }
            base = plane
            width = CVPixelBufferGetWidthOfPlane(pixelBuffer, 0)
            height = CVPixelBufferGetHeightOfPlane(pixelBuffer, 0)
            stride = CVPixelBufferGetBytesPerRowOfPlane(pixelBuffer, 0)
            switch format {
            case kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange:
                sample = { b, x, y, s in Int(b.load(fromByteOffset: y * s + x, as: UInt8.self)) }
                threshold = 126
            case kCVPixelFormatType_420YpCbCr8BiPlanarFullRange:
                sample = { b, x, y, s in Int(b.load(fromByteOffset: y * s + x, as: UInt8.self)) }
                threshold = 128
            default:
                // 10-bit: the value sits in the top 10 bits of a little-endian UInt16.
                sample = { b, x, y, s in
                    Int(UInt16(littleEndian: b.loadUnaligned(fromByteOffset: y * s + 2 * x, as: UInt16.self)) >> 6)
                }
                threshold = (format == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange
                             || format == kCVPixelFormatType_422YpCbCr10BiPlanarFullRange) ? 512 : 502
            }
        case kCVPixelFormatType_422YpCbCr8:   // 2vuy, video range
            guard let addr = CVPixelBufferGetBaseAddress(pixelBuffer) else { return nil }
            base = addr
            width = CVPixelBufferGetWidth(pixelBuffer)
            height = CVPixelBufferGetHeight(pixelBuffer)
            stride = CVPixelBufferGetBytesPerRow(pixelBuffer)
            sample = { b, x, y, s in Int(b.load(fromByteOffset: y * s + 2 * x + 1, as: UInt8.self)) }
            threshold = 126
        case kCVPixelFormatType_32BGRA:
            guard let addr = CVPixelBufferGetBaseAddress(pixelBuffer) else { return nil }
            base = addr
            width = CVPixelBufferGetWidth(pixelBuffer)
            height = CVPixelBufferGetHeight(pixelBuffer)
            stride = CVPixelBufferGetBytesPerRow(pixelBuffer)
            sample = { b, x, y, s in
                let o = y * s + 4 * x
                return (Int(b.load(fromByteOffset: o, as: UInt8.self))
                        + Int(b.load(fromByteOffset: o + 1, as: UInt8.self))
                        + Int(b.load(fromByteOffset: o + 2, as: UInt8.self))) / 3
            }
            threshold = 128
        default:
            return nil
        }
        guard width > 8, height > 8 else { return nil }
        let luma = UnsafeRawPointer(base)

        var colours: [Bool] = []
        colours.reserveCapacity(blockCount)
        for i in 0..<blockCount {
            let r = blockRect(i)
            let cx = Int(((r.x + r.width / 2) * Double(width)).rounded())
            let cy = Int(((r.y + r.height / 2) * Double(height)).rounded())
            var sum = 0
            for dy in -1...1 {
                for dx in -1...1 {
                    let x = min(max(cx + dx, 0), width - 1)
                    let y = min(max(cy + dy, 0), height - 1)
                    sum += sample(luma, x, y, stride)
                }
            }
            colours.append(sum / 9 >= threshold)
        }
        return id(fromBlocks: colours)
    }
}

/// The Mac-side half of the probe, timed on the Mac's own clock
/// (`CACurrentMediaTime`, the mach absolute time base). The injector notes
/// when it posts each tagged event; the canvas and the capture callback say
/// when that tag reached the app and the captured frame. Everything is behind
/// one lock and each call is a few arithmetic ops, so it is safe on the
/// capture queue. Only ever called while the probe canvas is showing.
final class PencilProbeMacTimeline: @unchecked Sendable {
    static let shared = PencilProbeMacTimeline()

    private let lock = NSLock()
    /// Post time per tag, in a direct-mapped ring: slot = tag % ringSize, and
    /// the slot's stored tag must match, so a stale or overwritten entry is
    /// never matched to a newer tag.
    private static let ringSize = 1024
    private var ringTags = [UInt16](repeating: 0, count: ringSize)
    private var ringTimes = [Double](repeating: 0, count: ringSize)

    private var lastCapturedID: UInt16?
    private var injectToApp: [Double] = []
    private var injectToCaptured: [Double] = []
    private var injectToDisplayed: [Double] = []
    private var framesRead = 0
    private var framesUnreadable = 0
    private var lastLog: Double?
    private static let maxSamples = 20_000

    private static let timebase: (numer: Double, denom: Double) = {
        var info = mach_timebase_info_data_t()
        mach_timebase_info(&info)
        return (Double(info.numer), Double(info.denom))
    }()

    /// Seconds on the `CACurrentMediaTime` base for a mach absolute time.
    static func seconds(fromMachTime ticks: UInt64) -> Double {
        Double(ticks) * timebase.numer / timebase.denom / 1_000_000_000
    }

    /// The injector, just before posting an event tagged `tag`. The first post
    /// for a tag wins: one sample can post several events.
    func notePost(tag: Int64) {
        let id = UInt16(truncatingIfNeeded: tag)
        guard id != 0 else { return }
        let now = CACurrentMediaTime()
        let slot = Int(id) % Self.ringSize
        lock.lock()
        if !(ringTags[slot] == id && now - ringTimes[slot] < 5) {
            ringTags[slot] = id
            ringTimes[slot] = now
        }
        lock.unlock()
    }

    private func postTime(_ id: UInt16) -> Double? {
        let slot = Int(id) % Self.ringSize
        return ringTags[slot] == id ? ringTimes[slot] : nil
    }

    /// The canvas, on receiving an event tagged `tag`.
    func noteAppReceived(tag: Int64) {
        let id = UInt16(truncatingIfNeeded: tag)
        let now = CACurrentMediaTime()
        lock.lock()
        if id != 0, let t = postTime(id), injectToApp.count < Self.maxSamples {
            injectToApp.append(now - t)
        }
        let line = dueLine(now: now)
        lock.unlock()
        if let line { Log.info(line) }
    }

    /// The capture callback, for a frame whose barcode read as `id` (nil =
    /// unreadable). `displayTime` is `SCStreamFrameInfo.displayTime` (mach
    /// absolute time) when the frame carried one.
    func noteCapturedFrame(id: UInt16?, displayTime: UInt64?) {
        let now = CACurrentMediaTime()
        lock.lock()
        if let id {
            framesRead += 1
            if id != lastCapturedID {
                lastCapturedID = id
                if id != 0, let t = postTime(id) {
                    if injectToCaptured.count < Self.maxSamples { injectToCaptured.append(now - t) }
                    if let displayTime, displayTime != 0, injectToDisplayed.count < Self.maxSamples {
                        injectToDisplayed.append(Self.seconds(fromMachTime: displayTime) - t)
                    }
                }
            }
        } else {
            framesUnreadable += 1
        }
        let line = dueLine(now: now)
        lock.unlock()
        if let line { Log.info(line) }
    }

    /// Caller holds the lock. Returns the 5 s summary line, if due and nonzero, and resets the window.
    private func dueLine(now: Double) -> String? {
        let start = lastLog ?? now
        lastLog = start
        guard now - start >= 5 else { return nil }
        lastLog = now
        guard !injectToApp.isEmpty || !injectToCaptured.isEmpty || !injectToDisplayed.isEmpty else {
            framesRead = 0
            framesUnreadable = 0
            return nil
        }
        func stat(_ v: [Double]) -> String {
            guard !v.isEmpty else { return "p50 - p95 -" }
            let s = v.sorted()
            func pct(_ q: Double) -> Double { s[min(s.count - 1, Int(Double(s.count) * q))] * 1000 }
            return String(format: "p50 %.1f p95 %.1f", pct(0.5), pct(0.95))
        }
        let line = "pencil probe mac: inject→app \(stat(injectToApp)) ms (n \(injectToApp.count)), "
            + "inject→displayed \(stat(injectToDisplayed)) ms, "
            + "inject→captured \(stat(injectToCaptured)) ms "
            + "(frames read \(framesRead), unreadable \(framesUnreadable))"
        injectToApp.removeAll(keepingCapacity: true)
        injectToCaptured.removeAll(keepingCapacity: true)
        injectToDisplayed.removeAll(keepingCapacity: true)
        framesRead = 0
        framesUnreadable = 0
        return line
    }
}
