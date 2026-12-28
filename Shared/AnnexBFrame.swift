import Foundation
import CoreMedia

/// Mac/legacy senders use four-byte Annex B delimiters. Search for the
/// final 1 with libc and keep slices into the packet until the one owned
/// copy into CoreMedia. A slice may have a nonzero startIndex.
struct AnnexBFrame {
    let prefix: Data?
    let units: [Data]

    init(_ data: Data) {
        var meta: Data?
        var slices = [Data]()
        data.withUnsafeBytes { (raw: UnsafeRawBufferPointer) in
            guard let base = raw.baseAddress, raw.count >= 4 else { return }
            var cursor = 3
            var start: Int?
            while cursor < raw.count, let match = memchr(base + cursor, 1, raw.count - cursor) {
                let end = base.distance(to: UnsafeRawPointer(match))
                cursor = end + 1
                guard raw[end - 1] == 0, raw[end - 2] == 0, raw[end - 3] == 0 else { continue }
                let stop = data.startIndex + end - 3
                if let start {
                    if start < stop { slices.append(data[start..<stop]) }
                } else if stop > data.startIndex {
                    meta = Data(data[..<stop])
                }
                start = data.startIndex + cursor
                cursor += 3
            }
            if let start, start < data.endIndex { slices.append(data[start...]) }
        }
        prefix = meta
        units = slices
    }

    static func block(_ units: [Data]) -> CMBlockBuffer? {
        let count = units.reduce(0) { $0 + $1.count + 4 }
        guard count > 0 else { return nil }
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(allocator: kCFAllocatorDefault,
                memoryBlock: nil, blockLength: count, blockAllocator: kCFAllocatorDefault,
                customBlockSource: nil, offsetToData: 0, dataLength: count, flags: 0,
                blockBufferOut: &block) == noErr, let block,
              CMBlockBufferAssureBlockMemory(block) == noErr else { return nil }
        var address: UnsafeMutablePointer<Int8>?
        var contiguous = 0
        guard CMBlockBufferGetDataPointer(block, atOffset: 0, lengthAtOffsetOut: &contiguous,
                totalLengthOut: nil, dataPointerOut: &address) == noErr,
              let address, contiguous >= count else { return nil }
        let dst = UnsafeMutableRawPointer(address)
        var offset = 0
        for unit in units {
            guard !unit.isEmpty, var size = UInt32(exactly: unit.count)?.bigEndian else { return nil }
            memcpy(dst + offset, &size, 4)
            offset += 4
            unit.withUnsafeBytes { raw in
                if let base = raw.baseAddress { (dst + offset).copyMemory(from: base, byteCount: raw.count) }
            }
            offset += unit.count
        }
        return block
    }
}
