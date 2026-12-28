import CoreMedia
import XCTest

final class EncoderBurstTests: XCTestCase {
    func testIdleMediaTimeIsBoundedButNormalPacingIsPreserved() {
        var clock = EncoderMediaTime()
        func sample(_ n: Int64) -> Double {
            clock.next(CMTime(value: n, timescale: 120), fps: 120, h264: true).seconds
        }
        XCTAssertEqual(sample(120), 1)
        XCTAssertEqual(sample(121), 121.0 / 120, accuracy: 0.000001)
        XCTAssertEqual(sample(123), 123.0 / 120, accuracy: 0.000001)
        XCTAssertEqual(sample(723), 127.0 / 120, accuracy: 0.000001)
        XCTAssertEqual(sample(724), 128.0 / 120, accuracy: 0.000001)
        XCTAssertEqual(sample(724), 129.0 / 120, accuracy: 0.000001)
        XCTAssertEqual(sample(1), 130.0 / 120, accuracy: 0.000001)
    }

    func testMediaTimeBypassesHEVCAndStandardRefresh() {
        for (fps, h264) in [(60, true), (120, false)] {
            var clock = EncoderMediaTime()
            for stamp in [CMTime.zero, CMTime(value: 600, timescale: 120)] {
                XCTAssertEqual(clock.next(stamp, fps: fps, h264: h264), stamp)
            }
        }
    }

    func testBurstControlsStayOutOfLegacyProfiles() {
        func mode(_ fps: Int, _ codec: String = "h264") -> VideoStreamConfiguration {
            VideoStreamConfiguration(codec: codec, encodedSize: PixelSize(width: 2388, height: 1668),
                                     bitrate: 18_000_000, framesPerSecond: fps)
        }
        XCTAssertNil(VideoEncoder.burstLimits(mode(60), bitrate: 18_000_000))
        XCTAssertNil(VideoEncoder.burstLimits(mode(120, "hevc"), bitrate: 80_000_000))
        XCTAssertNil(VideoEncoder.burstQP(mode(120), bitrate: 18_000_000))
        XCTAssertEqual(VideoEncoder.burstLimits(mode(120), bitrate: 80_000_000), [1_250_000, 0.1])
        XCTAssertEqual(VideoEncoder.burstQP(mode(120), bitrate: 80_000_000), 22)
        XCTAssertEqual(VideoEncoder.burstQP(mode(90), bitrate: 50_000_000), 20)
    }
}
