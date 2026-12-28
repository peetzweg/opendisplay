import XCTest
import CoreMedia

final class AnnexBFrameTests: XCTestCase {
    func testPacketSliceAndOwnedBlock() throws {
        var bytes = Data([55, 55, 55, 123, 125, 0, 0, 0, 1, 0x67, 1, 2,
                          0, 0, 0, 1, 0x68, 0, 0, 3, 1, 0, 0, 0, 1, 0x65, 42])
        let block = try makeBlock(bytes.dropFirst(3))
        bytes.removeAll()
        var result = Data(count: CMBlockBufferGetDataLength(block))
        let status = result.withUnsafeMutableBytes { dest in
            CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: dest.count, destination: dest.baseAddress!)
        }
        XCTAssertEqual(status, noErr)
        XCTAssertEqual(result, Data([0,0,0,3,0x67,1,2,0,0,0,5,0x68,0,0,3,1,0,0,0,2,0x65,42]))
    }
    private func makeBlock(_ packet: Data) throws -> CMBlockBuffer {
        let sample = AnnexBFrame(packet)
        XCTAssertEqual(sample.prefix, Data("{}".utf8))
        return try XCTUnwrap(AnnexBFrame.block(sample.units))
    }
    func testEmptyTruncatedAndAdjacentUnits() {
        for packet in [Data(), Data([0,0,1]), Data([0,0,0,1]), Data([0,0,0,1,0,0,0,1])] {
            XCTAssertTrue(AnnexBFrame(packet).units.isEmpty)
        }
        XCTAssertNil(AnnexBFrame.block([]))
        XCTAssertNil(AnnexBFrame.block([Data()]))
        let sample = AnnexBFrame(Data([0,0,0,1,0,0,0,1,64,1,0,0,0,1,38,1]))
        XCTAssertEqual(sample.units, [Data([64,1]),Data([38,1])])
    }
}
