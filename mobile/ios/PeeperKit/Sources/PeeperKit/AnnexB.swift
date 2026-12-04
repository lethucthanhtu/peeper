import Foundation

public enum VideoCodecKind: Sendable {
    case h264, h265

    /// Parameter sets a format description needs: H.264 SPS + PPS, H.265 VPS + SPS + PPS.
    public var requiredParameterSets: Int {
        switch self {
        case .h264: return 2
        case .h265: return 3
        }
    }

    /// NAL unit type from the first byte of the NAL unit (the header).
    func nalType(_ header: UInt8) -> UInt8 {
        switch self {
        case .h264: return header & 0x1F
        case .h265: return (header >> 1) & 0x3F
        }
    }

    /// SPS, PPS and (H.265) VPS live in the format description; access unit delimiters carry
    /// nothing a decoder needs. None of them are copied into the sample data.
    func isDroppedFromSamples(_ header: UInt8) -> Bool {
        let type = nalType(header)
        switch self {
        case .h264: return type == 7 || type == 8 || type == 9
        case .h265: return type == 32 || type == 33 || type == 34 || type == 35
        }
    }
}

/// Converts the engine's Annex B access units (`00 00 00 01` start codes) to the length-prefixed
/// form `CMSampleBuffer` wants (AVCC for H.264, HVCC for H.265), 4-byte big-endian lengths.
public enum AnnexB {
    /// NAL units of an Annex B buffer, without start codes and without trailing zero bytes. Both
    /// 3-byte and 4-byte start codes are accepted. Bytes before the first start code are ignored.
    public static func nalUnits(in data: Data) -> [Data] {
        let bytes = [UInt8](data)
        let count = bytes.count
        var starts: [Int] = []
        var i = 0
        while i + 2 < count {
            if bytes[i + 2] > 1 {
                // No start code can begin at i, i + 1 or i + 2.
                i += 3
            } else if bytes[i] == 0 && bytes[i + 1] == 0 && bytes[i + 2] == 1 {
                starts.append(i + 3)
                i += 3
            } else {
                i += 1
            }
        }
        var units: [Data] = []
        for (k, start) in starts.enumerated() {
            var end = k + 1 < starts.count ? starts[k + 1] - 3 : count
            while end > start && bytes[end - 1] == 0 { end -= 1 }
            if end > start { units.append(Data(bytes[start..<end])) }
        }
        return units
    }

    /// The sample data for one access unit: every NAL unit except parameter sets and delimiters,
    /// each behind a 4-byte big-endian length. Empty when the access unit holds no picture data;
    /// the caller then skips it.
    public static func lengthPrefixed(_ annexB: Data, codec: VideoCodecKind) -> Data {
        var out = Data()
        for nal in nalUnits(in: annexB) {
            guard let header = nal.first, !codec.isDroppedFromSamples(header) else { continue }
            let length = UInt32(nal.count)
            out.append(UInt8((length >> 24) & 0xFF))
            out.append(UInt8((length >> 16) & 0xFF))
            out.append(UInt8((length >> 8) & 0xFF))
            out.append(UInt8(length & 0xFF))
            out.append(nal)
        }
        return out
    }

    /// Whether `parameterSets` is enough to build a format description for `codec`: the right
    /// count and no empty set.
    public static func hasParameterSets(_ parameterSets: [Data], codec: VideoCodecKind) -> Bool {
        parameterSets.count >= codec.requiredParameterSets && parameterSets.allSatisfy { !$0.isEmpty }
    }
}

/// Backpressure and keyframe gating in front of the display layer.
///
/// When the layer cannot take more data, a non-key access unit is dropped. Every access unit after
/// that one would reference a picture the decoder never saw, so non-key units are dropped until
/// the next keyframe. A keyframe is always admitted: it is the way back to a clean picture, and
/// the layer buffers it. The gate starts closed to non-key units, which also covers a stream
/// start and a format change.
public struct AccessUnitGate: Sendable {
    private var needsKeyframe = true

    public init() {}

    /// Call again after a format change, when the decoder session is rebuilt.
    public mutating func reset() { needsKeyframe = true }

    public mutating func admit(keyframe: Bool, layerReady: Bool) -> Bool {
        if keyframe {
            needsKeyframe = false
            return true
        }
        if needsKeyframe { return false }
        if !layerReady {
            needsKeyframe = true
            return false
        }
        return true
    }
}
