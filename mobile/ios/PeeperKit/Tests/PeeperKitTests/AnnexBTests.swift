import XCTest
@testable import PeeperKit

final class AnnexBTests: XCTestCase {
    private let sc4: [UInt8] = [0, 0, 0, 1]
    private let sc3: [UInt8] = [0, 0, 1]

    // H.264 headers: SPS 0x67 (type 7), PPS 0x68 (8), AUD 0x09 (9), IDR 0x65 (5), non-IDR 0x41 (1).
    private let sps: [UInt8] = [0x67, 0x42, 0x00, 0x1F]
    private let pps: [UInt8] = [0x68, 0xCE, 0x3C, 0x80]
    private let idr: [UInt8] = [0x65, 0x88, 0x84, 0x00, 0x10]
    private let slice: [UInt8] = [0x41, 0x9A, 0x24, 0x6C]

    func testSplitsFourByteStartCodes() {
        let data = Data(sc4 + sps + sc4 + pps + sc4 + idr)
        let units = AnnexB.nalUnits(in: data)
        XCTAssertEqual(units, [Data(sps), Data(pps), Data(idr)])
    }

    func testSplitsThreeByteStartCodesAndMixed() {
        let data = Data(sc3 + sps + sc4 + pps + sc3 + slice)
        XCTAssertEqual(AnnexB.nalUnits(in: data), [Data(sps), Data(pps), Data(slice)])
    }

    func testTrailingZerosBelongToTheStartCodeNotTheNal() {
        // The 4-byte start code's leading zero must not be glued to the previous NAL.
        let data = Data(sc4 + slice + [0, 0] + sc4 + slice)
        XCTAssertEqual(AnnexB.nalUnits(in: data), [Data(slice), Data(slice)])
    }

    func testEmulationPreventionBytesAreKept() {
        // 00 00 03 inside a NAL is data, not a start code.
        let nal: [UInt8] = [0x65, 0x00, 0x00, 0x03, 0x01, 0xAA]
        XCTAssertEqual(AnnexB.nalUnits(in: Data(sc4 + nal)), [Data(nal)])
    }

    func testNoStartCodeMeansNoUnits() {
        XCTAssertTrue(AnnexB.nalUnits(in: Data([1, 2, 3, 4])).isEmpty)
        XCTAssertTrue(AnnexB.nalUnits(in: Data()).isEmpty)
        XCTAssertTrue(AnnexB.nalUnits(in: Data(sc4)).isEmpty)
    }

    func testH264KeyframeBecomesAvccWithoutParameterSets() {
        let aud: [UInt8] = [0x09, 0xF0]
        let data = Data(sc4 + aud + sc4 + sps + sc4 + pps + sc4 + idr)
        let out = AnnexB.lengthPrefixed(data, codec: .h264)
        XCTAssertEqual(out, Data([0, 0, 0, UInt8(idr.count)] + idr))
    }

    func testH264DeltaFrameAvcc() {
        let out = AnnexB.lengthPrefixed(Data(sc4 + slice), codec: .h264)
        XCTAssertEqual(out, Data([0, 0, 0, 4] + slice))
    }

    func testMultipleSlicesKeepOrderAndPrefixLengths() {
        let out = AnnexB.lengthPrefixed(Data(sc3 + slice + sc3 + idr), codec: .h264)
        XCTAssertEqual(out, Data([0, 0, 0, 4] + slice + [0, 0, 0, 5] + idr))
    }

    func testLengthIsBigEndianAcrossBytes() {
        let big = [UInt8](repeating: 0x55, count: 0x0102_03 - 1)
        let nal: [UInt8] = [0x41] + big
        XCTAssertEqual(nal.count, 0x0102_03)
        let out = AnnexB.lengthPrefixed(Data(sc4 + nal), codec: .h264)
        XCTAssertEqual(Array(out.prefix(4)), [0x00, 0x01, 0x02, 0x03])
        XCTAssertEqual(out.count, 4 + nal.count)
    }

    func testH265DropsVpsSpsPpsAndAudKeepsSlices() {
        // H.265 header byte = type << 1: VPS 32 -> 0x40, SPS 33 -> 0x42, PPS 34 -> 0x44,
        // AUD 35 -> 0x46, IDR_W_RADL 19 -> 0x26, TRAIL_R 1 -> 0x02. Second header byte is 0x01.
        let vps: [UInt8] = [0x40, 0x01, 0x0C]
        let sps5: [UInt8] = [0x42, 0x01, 0x01]
        let pps5: [UInt8] = [0x44, 0x01, 0xC1]
        let aud5: [UInt8] = [0x46, 0x01, 0x50]
        let idr5: [UInt8] = [0x26, 0x01, 0xAF, 0x08]
        let trail: [UInt8] = [0x02, 0x01, 0xD0]
        let key = AnnexB.lengthPrefixed(Data(sc4 + aud5 + sc4 + vps + sc4 + sps5 + sc4 + pps5 + sc4 + idr5), codec: .h265)
        XCTAssertEqual(key, Data([0, 0, 0, 4] + idr5))
        let delta = AnnexB.lengthPrefixed(Data(sc4 + trail), codec: .h265)
        XCTAssertEqual(delta, Data([0, 0, 0, 3] + trail))
    }

    func testH264TypeNumbersAreNotConfusedWithH265() {
        // 0x42 is an H.264 slice type 2 but an H.265 SPS: the codec decides.
        let nal: [UInt8] = [0x42, 0x01, 0x01]
        XCTAssertEqual(AnnexB.lengthPrefixed(Data(sc4 + nal), codec: .h264), Data([0, 0, 0, 3] + nal))
        XCTAssertTrue(AnnexB.lengthPrefixed(Data(sc4 + nal), codec: .h265).isEmpty)
    }

    func testParameterSetsOnlyAccessUnitIsEmpty() {
        XCTAssertTrue(AnnexB.lengthPrefixed(Data(sc4 + sps + sc4 + pps), codec: .h264).isEmpty)
    }

    func testParameterSetRequirements() {
        let a = Data(sps), b = Data(pps), c = Data([1])
        XCTAssertTrue(AnnexB.hasParameterSets([a, b], codec: .h264))
        XCTAssertFalse(AnnexB.hasParameterSets([a], codec: .h264))
        XCTAssertFalse(AnnexB.hasParameterSets([a, b], codec: .h265))
        XCTAssertTrue(AnnexB.hasParameterSets([c, a, b], codec: .h265))
        XCTAssertFalse(AnnexB.hasParameterSets([a, Data()], codec: .h264))
    }

    func testGateWaitsForKeyframeAtStart() {
        var gate = AccessUnitGate()
        XCTAssertFalse(gate.admit(keyframe: false, layerReady: true))
        XCTAssertTrue(gate.admit(keyframe: true, layerReady: true))
        XCTAssertTrue(gate.admit(keyframe: false, layerReady: true))
    }

    func testGateDropsDeltasUntilNextKeyframeAfterBackpressure() {
        var gate = AccessUnitGate()
        XCTAssertTrue(gate.admit(keyframe: true, layerReady: true))
        XCTAssertFalse(gate.admit(keyframe: false, layerReady: false), "layer is busy")
        XCTAssertFalse(gate.admit(keyframe: false, layerReady: true), "its reference is gone")
        XCTAssertTrue(gate.admit(keyframe: true, layerReady: false), "a keyframe always goes in")
        XCTAssertTrue(gate.admit(keyframe: false, layerReady: true))
    }

    func testGateResetOnFormatChange() {
        var gate = AccessUnitGate()
        XCTAssertTrue(gate.admit(keyframe: true, layerReady: true))
        gate.reset()
        XCTAssertFalse(gate.admit(keyframe: false, layerReady: true))
    }
}
