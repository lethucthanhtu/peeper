import AVFoundation
import CoreMedia
import PeeperKit

/// Receives access units from the engine and feeds them to an `AVSampleBufferDisplayLayer`.
///
/// The engine delivers Annex B; `PeeperKit.AnnexB` converts each access unit to length-prefixed
/// NAL units, and `onFormat` builds the `CMVideoFormatDescription` from the raw parameter sets.
/// All state lives on one serial queue, so engine threads never race each other. One sink serves
/// one `startLive` call; after `cancel()` it ignores everything the engine still sends.
final class PeeperVideoSink: VideoSink, @unchecked Sendable {
    private let layer: AVSampleBufferDisplayLayer
    private let queue = DispatchQueue(label: "app.peeper.video-sink", qos: .userInitiated)
    private let reportFirstFrame: @Sendable () -> Void
    private let reportEnd: @Sendable (StreamEndKind) -> Void

    // Guarded by `queue`.
    private var codec: VideoCodecKind = .h264
    private var formatDescription: CMVideoFormatDescription?
    private var gate = AccessUnitGate()
    private var announcedFirstFrame = false
    private var cancelled = false

    init(layer: AVSampleBufferDisplayLayer,
         onFirstFrame: @escaping @Sendable () -> Void,
         onEnd: @escaping @Sendable (StreamEndKind) -> Void) {
        self.layer = layer
        self.reportFirstFrame = onFirstFrame
        self.reportEnd = onEnd
    }

    /// After this returns nothing more reaches the layer or the callbacks.
    func cancel() {
        queue.sync { cancelled = true }
    }

    // MARK: VideoSink

    func onFormat(format: VideoFormat) {
        queue.async { [self] in
            guard !cancelled else { return }
            let kind = format.codec.kind
            let sets = format.parameterSets
            guard AnnexB.hasParameterSets(sets, codec: kind),
                  let description = Self.makeFormatDescription(codec: kind, parameterSets: sets) else {
                formatDescription = nil
                reportEnd(.unsupported)
                return
            }
            codec = kind
            formatDescription = description
            gate.reset()
        }
    }

    func onAccessUnit(au: AccessUnit) {
        queue.async { [self] in
            guard !cancelled, let description = formatDescription else { return }
            if layer.status == .failed {
                // The layer stops on a decode error or after the app was interrupted; start clean
                // and wait for the next keyframe.
                layer.flush()
                gate.reset()
            }
            guard gate.admit(keyframe: au.keyframe, layerReady: layer.isReadyForMoreMediaData) else { return }
            let payload = AnnexB.lengthPrefixed(au.data, codec: codec)
            guard !payload.isEmpty,
                  let sample = Self.makeSample(payload, ptsUs: au.ptsUs, keyframe: au.keyframe,
                                               description: description) else { return }
            layer.enqueue(sample)
            if !announcedFirstFrame {
                announcedFirstFrame = true
                reportFirstFrame()
            }
        }
    }

    func onEnd(reason: StreamEnd) {
        queue.async { [self] in
            guard !cancelled else { return }
            layer.flushAndRemoveImage()
            reportEnd(reason.kind)
        }
    }

    // MARK: CoreMedia

    static func makeFormatDescription(codec: VideoCodecKind, parameterSets: [Data]) -> CMVideoFormatDescription? {
        // One contiguous copy so the pointers stay valid for the whole CoreMedia call.
        var storage = [UInt8]()
        var offsets = [Int]()
        var sizes = [Int]()
        for set in parameterSets {
            offsets.append(storage.count)
            sizes.append(set.count)
            storage.append(contentsOf: set)
        }
        var description: CMVideoFormatDescription?
        let status: OSStatus = storage.withUnsafeBufferPointer { buffer in
            guard let base = buffer.baseAddress else { return kCMFormatDescriptionBridgeError_InvalidParameter }
            let pointers = offsets.map { base + $0 }
            switch codec {
            case .h264:
                return CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    allocator: kCFAllocatorDefault, parameterSetCount: pointers.count,
                    parameterSetPointers: pointers, parameterSetSizes: sizes,
                    nalUnitHeaderLength: 4, formatDescriptionOut: &description)
            case .h265:
                return CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                    allocator: kCFAllocatorDefault, parameterSetCount: pointers.count,
                    parameterSetPointers: pointers, parameterSetSizes: sizes,
                    nalUnitHeaderLength: 4, extensions: nil, formatDescriptionOut: &description)
            }
        }
        return status == noErr ? description : nil
    }

    static func makeSample(_ payload: Data, ptsUs: Int64, keyframe: Bool,
                           description: CMVideoFormatDescription) -> CMSampleBuffer? {
        let length = payload.count
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(
            allocator: kCFAllocatorDefault, memoryBlock: nil, blockLength: length,
            blockAllocator: kCFAllocatorDefault, customBlockSource: nil, offsetToData: 0,
            dataLength: length, flags: 0, blockBufferOut: &block) == kCMBlockBufferNoErr,
              let block else { return nil }
        let copied = payload.withUnsafeBytes { raw -> OSStatus in
            guard let base = raw.baseAddress else { return kCMBlockBufferBadPointerParameterErr }
            return CMBlockBufferReplaceDataBytes(
                with: base, blockBuffer: block, offsetIntoDestination: 0, dataLength: length)
        }
        guard copied == kCMBlockBufferNoErr else { return nil }

        var timing = CMSampleTimingInfo(
            duration: .invalid,
            presentationTimeStamp: CMTime(value: ptsUs, timescale: 1_000_000),
            decodeTimeStamp: .invalid)
        var size = length
        var sample: CMSampleBuffer?
        guard CMSampleBufferCreateReady(
            allocator: kCFAllocatorDefault, dataBuffer: block, formatDescription: description,
            sampleCount: 1, sampleTimingEntryCount: 1, sampleTimingArray: &timing,
            sampleSizeEntryCount: 1, sampleSizeArray: &size, sampleBufferOut: &sample) == noErr,
              let sample else { return nil }

        // Live video has no timebase to schedule against: show each picture as soon as it decodes.
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: true),
           CFArrayGetCount(attachments) > 0 {
            let dictionary = unsafeBitCast(CFArrayGetValueAtIndex(attachments, 0), to: CFMutableDictionary.self)
            CFDictionarySetValue(
                dictionary,
                Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
                Unmanaged.passUnretained(kCFBooleanTrue).toOpaque())
            if !keyframe {
                CFDictionarySetValue(
                    dictionary,
                    Unmanaged.passUnretained(kCMSampleAttachmentKey_NotSync).toOpaque(),
                    Unmanaged.passUnretained(kCFBooleanTrue).toOpaque())
            }
        }
        return sample
    }
}
