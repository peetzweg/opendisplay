// Performance overlay (Steam-Deck style, opt-in). Compiled into BOTH
// targets: the iOS receiver shows it over the stream, and the Mac app's
// receiver-mode video window reuses it unchanged. Pure SwiftUI — keep it
// UIKit/AppKit-free. The numbers come from PerfStats (StreamReceiver).

import SwiftUI

// MARK: - Performance overlay (Steam-Deck style, opt-in via Settings)

struct PerfOverlay: View {
    let stats: PerfStats
    let videoSize: CGSize

    var body: some View {
        VStack(spacing: 8) {
            // Metrics wrap onto extra rows when the width doesn't fit —
            // portrait iPhone is ~390pt, far less than one full row.
            MetricsRow {
                // Transport badge — the question "is this cable or WiFi?"
                Text(stats.transport)
                    .font(.system(size: 12, weight: .bold, design: .monospaced))
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Capsule().fill(
                        stats.transport == "USB" || stats.transport == "Cable"
                            ? Color.green.opacity(0.35)
                        : stats.transport == "WiFi" ? Color.blue.opacity(0.4)
                        : Color.gray.opacity(0.3)))
                    .foregroundColor(.white)
                if !stats.codec.isEmpty {
                    Text(stats.codec)
                        .font(.system(size: 12, weight: .bold, design: .monospaced))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(Capsule().fill(Color.white.opacity(0.15)))
                        .foregroundColor(.white)
                }
                // Frame rate is the number people know; lead with it.
                VStack(spacing: 1) {
                    Text("\(stats.fps)")
                        .font(.system(size: 22, weight: .bold, design: .monospaced))
                        .foregroundColor(stats.fps >= 50 ? Color.green
                                         : stats.fps >= 28 ? Color.yellow : Color.orange)
                    Text("FPS")
                        .font(.system(size: 8, weight: .semibold, design: .monospaced))
                        .foregroundColor(.white.opacity(0.6))
                }
                metric("hitches", "\(stats.hitches)")

                if stats.e2eP50 > 0 {
                    metric("latency", String(format: "%.0f ms", stats.e2eP50))
                    metric("p95", String(format: "%.0f ms", stats.e2eP95))
                    metric("encode", String(format: "%.0f ms", stats.encodeP50))
                }
                if stats.decodeP50 > 0 {
                    metric("decode", String(format: "%.1f ms", stats.decodeP50))
                }
                if stats.photonP50 > 0 {
                    // True capture→glass latency (Metal presented handler) —
                    // the only number that includes display vsync.
                    metric("photon", String(format: "%.0f ms", stats.photonP50))
                }
                if stats.inputP50 > 0 {
                    // touch→CGEvent on the Mac; full touch-to-photon adds
                    // the render+capture wait and one e2e on top.
                    metric("input", String(format: "%.0f ms", stats.inputP50))
                }
                metric("rtt", String(format: "%.0f ms", stats.rttMs))
                if stats.capFps > 0 {
                    metric("Mac cap", "\(stats.capFps)")
                }
                metric("Mbit/s", String(format: "%.1f", stats.mbps))
                metric("stalls", "\(stats.stalls)")
                metric("cursor/s", "\(stats.cursorPerSec)")
                if stats.cursorLost > 0 {
                    metric("cursor lost", "\(stats.cursorLost)")
                }
                metric("enc↓", "\(stats.macEncDrops)")
                metric("net↓", "\(stats.macNetDrops)")
                if stats.macPending > 0 {
                    metric("queue", "\(stats.macPending)")
                }
                if stats.decodeFlushes > 0 {
                    metric("flushes", "\(stats.decodeFlushes)")
                }
                metric("res", "\(Int(videoSize.width))×\(Int(videoSize.height))")
            }
            // Two graphs side by side where they fit (landscape), stacked
            // where they don't (portrait). Without ViewThatFits (iOS 15,
            // macOS 11) always stack: two 220pt graphs never fit a 320pt or
            // 375pt phone, and stacking costs nothing on a Mac window.
            if #available(iOS 16, macOS 13, *) {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 14) { graphs }
                    VStack(spacing: 8) { graphs }
                }
            } else {
                VStack(spacing: 8) { graphs }
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 9)
        .background(RoundedRectangle(cornerRadius: 12).fill(Color.black.opacity(0.55)))
        .padding(.horizontal, 8)
    }

    @ViewBuilder
    private var graphs: some View {
        graph("latency ms (cap→display)",
              BarGraph(samples: stats.e2eSamples, ceiling: 80,
                       good: 25, warn: 40, reference: nil))
        graph("frame interval ms (line = 60 fps)",
              BarGraph(samples: stats.samples, ceiling: 60,
                       good: 25, warn: 50, reference: 16.7))
    }

    private func metric(_ label: String, _ value: String) -> some View {
        VStack(spacing: 1) {
            Text(value)
                .font(.system(size: 13, weight: .semibold, design: .monospaced))
                .foregroundColor(.white)
            Text(label)
                .font(.system(size: 8, design: .monospaced))
                .foregroundColor(.white.opacity(0.5))
        }
    }

    private func graph(_ label: String, _ content: BarGraph) -> some View {
        VStack(spacing: 2) {
            content.frame(width: 220, height: 38)
            Text(label)
                .font(.system(size: 8, design: .monospaced))
                .foregroundColor(.white.opacity(0.5))
        }
    }
}

/// Left-aligned wrapping row: children flow onto as many rows as the
/// proposed width requires. Keeps the perf overlay inside the screen in
/// portrait instead of clipping off both edges. `Layout` needs iOS 16 /
/// macOS 13; below that an adaptive grid wraps the same way, with fixed
/// column pitch instead of per-item widths, which is fine for a HUD.
struct MetricsRow<Content: View>: View {
    @ViewBuilder var content: () -> Content

    var body: some View {
        if #available(iOS 16, macOS 13, *) {
            FlowLayout(hSpacing: 14, vSpacing: 8) { content() }
        } else {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 64), spacing: 14, alignment: .leading)],
                      alignment: .leading, spacing: 8) { content() }
        }
    }
}

@available(iOS 16, macOS 13, *)
struct FlowLayout: Layout {
    var hSpacing: CGFloat = 14
    var vSpacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews,
                      cache: inout ()) -> CGSize {
        let maxWidth = proposal.width ?? .infinity
        var x: CGFloat = 0, y: CGFloat = 0
        var rowHeight: CGFloat = 0, width: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0, x + size.width > maxWidth {
                x = 0
                y += rowHeight + vSpacing
                rowHeight = 0
            }
            x += size.width + hSpacing
            rowHeight = max(rowHeight, size.height)
            width = max(width, x - hSpacing)
        }
        return CGSize(width: width, height: y + rowHeight)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize,
                       subviews: Subviews, cache: inout ()) {
        var x = bounds.minX, y = bounds.minY
        var rowHeight: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > bounds.minX, x + size.width > bounds.maxX {
                x = bounds.minX
                y += rowHeight + vSpacing
                rowHeight = 0
            }
            subview.place(at: CGPoint(x: x, y: y), proposal: .unspecified)
            x += size.width + hSpacing
            rowHeight = max(rowHeight, size.height)
        }
    }
}

/// Bar graph over a rolling sample window with green/yellow/red thresholds
/// and an optional reference line (e.g. 16.7 ms = 60 fps).
struct BarGraph: View {
    let samples: [Double]
    let ceiling: Double
    let good: Double
    let warn: Double
    let reference: Double?

    // Shapes rather than Canvas: Canvas is macOS 12 / iOS 15, and the Mac
    // receiver also runs on macOS 11.
    var body: some View {
        ZStack {
            Bars(samples: samples, ceiling: ceiling, upper: good)
                .fill(Color.green.opacity(0.85))
            Bars(samples: samples, ceiling: ceiling, lower: good, upper: warn)
                .fill(Color.yellow.opacity(0.85))
            Bars(samples: samples, ceiling: ceiling, lower: warn)
                .fill(Color.red.opacity(0.85))
            if let reference {
                ReferenceLine(fraction: reference / ceiling)
                    .stroke(Color.white.opacity(0.35), lineWidth: 0.5)
            }
        }
    }
}

/// One colour's bars: samples in the (lower, upper] range, drawn at their
/// own slots. Plain value properties (no closure) keep the Shape Sendable.
private struct Bars: Shape {
    let samples: [Double]
    let ceiling: Double
    var lower: Double? = nil
    var upper: Double? = nil

    func path(in rect: CGRect) -> Path {
        var path = Path()
        guard !samples.isEmpty, ceiling > 0, rect.height > 0 else { return path }
        let barWidth = rect.width / CGFloat(max(samples.count, 1))
        for (i, ms) in samples.enumerated() where accepted(ms) {
            let h = min(max(ms / ceiling, 0), 1) * rect.height
            path.addRect(CGRect(x: rect.minX + CGFloat(i) * barWidth,
                                y: rect.maxY - h,
                                width: max(barWidth - 0.5, 0.5),
                                height: h))
        }
        return path
    }

    private func accepted(_ ms: Double) -> Bool {
        (lower.map { ms > $0 } ?? true) && (upper.map { ms <= $0 } ?? true)
    }
}

/// The horizontal reference line (e.g. 60 fps), at `fraction` of the height.
private struct ReferenceLine: Shape {
    let fraction: Double

    func path(in rect: CGRect) -> Path {
        var path = Path()
        let y = rect.maxY - min(max(fraction, 0), 1) * rect.height
        path.move(to: CGPoint(x: rect.minX, y: y))
        path.addLine(to: CGPoint(x: rect.maxX, y: y))
        return path
    }
}

