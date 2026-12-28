import AppKit

/// A large redraw after light traffic may find the reliable path cold
/// even when cursor traffic and UDP video are flowing. Give the TCP stack
/// a head start during hardware encode. Skip ordinary window repaints.
struct OpeningProbe {
    private var lastBulk = -Double.infinity
    private var lastProbe = -Double.infinity
    private var lastCapture: Double?
    private var wasFullRedraw = false
    private var pending = false

    // A valid, ignorable control frame, well below the receiver's JSON limit.
    static let packet: Data = {
        var body = Data(#"{"type":"wvWarm"}"#.utf8)
        body.append(Data(repeating: 0x20, count: 8192 - body.count))
        var header = UInt32(body.count).bigEndian
        var frame = Data(bytes: &header, count: 4)
        frame.append(body)
        return frame
    }()

    mutating func noteVideo(bytes: Int, at now: Double) {
        if bytes >= 8_192 {
            lastBulk = now
            wasFullRedraw = false
        }
    }

    func eligible(at now: Double, queued: Int) -> Bool {
        !pending && queued == 0 && now - lastBulk >= 0.4 && now - lastProbe >= 1.5
    }

    /// ScreenCaptureKit may omit dirty rects, supply dictionaries, or
    /// describe a full HiDPI redraw in points. A real gap is a second,
    /// independent hint. Track it even when the path is currently busy.
    mutating func resumed(at now: Double) -> Bool {
        defer { lastCapture = now }
        guard let lastCapture else { return false }
        return now - lastCapture >= 0.12
    }

    static func coverage(_ values: [Any], frame: CGRect) -> Double {
        let area = frame.width * frame.height
        guard area.isFinite, area > 0 else { return 0 }
        var changed: CGFloat = 0
        for value in values.prefix(128) {
            let dirty: CGRect
            if let dict = value as? NSDictionary, let rect = CGRect(dictionaryRepresentation: dict) {
                dirty = rect
            } else if let v = value as? NSValue, !(value is NSNumber),
                      strcmp(v.objCType, NSValue(rect: .zero).objCType) == 0 {
                dirty = v.rectValue
            } else { continue }
            let rect = dirty.intersection(frame)
            if !rect.isNull { changed += rect.width * rect.height }
            if changed >= area { return 1 }
        }
        return changed / area
    }

    mutating func begin(at now: Double, queued: Int, coverage: Double, resumed: Bool = false) -> Bool {
        guard coverage.isFinite else { return false }
        // No second preflight during continuous full-screen animation.
        let full = coverage >= 0.95
        let edge = full && !wasFullRedraw
        wasFullRedraw = full
        guard eligible(at: now, queued: queued), edge || resumed else { return false }
        lastProbe = now
        pending = true
        return true
    }

    mutating func finish() { pending = false }
}
