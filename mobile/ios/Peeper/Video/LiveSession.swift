import AVFoundation
import PeeperKit
import SwiftUI

/// One live view of one camera: the display layer, the engine's `LiveStream` and what the UI
/// needs to say about it. Start and stop are safe to call in any order and any number of times;
/// each start gets a generation number so late callbacks from a previous start are ignored.
@MainActor
final class LiveSession: ObservableObject {
    enum Phase: Equatable {
        case idle
        case connecting
        case playing
        case ended(StreamEndKind)
        /// `start_live` itself failed; the text is already localised.
        case failed(String)
    }

    @Published private(set) var phase: Phase = .idle
    let layer = AVSampleBufferDisplayLayer()

    private var stream: LiveStream?
    private var sink: PeeperVideoSink?
    private var generation = 0

    func start(store: EngineStore, cameraId: String, quality: LiveQuality) {
        guard phase == .idle || isFinished else { return }
        generation += 1
        let current = generation
        phase = .connecting

        let sink = PeeperVideoSink(
            layer: layer,
            onFirstFrame: { [weak self] in
                Task { @MainActor in self?.firstFrame(generation: current) }
            },
            onEnd: { [weak self] kind in
                Task { @MainActor in self?.ended(kind, generation: current) }
            })
        self.sink = sink

        Task {
            do {
                let started = try await store.startLive(cameraId: cameraId, quality: quality, sink: sink)
                if current == generation {
                    stream = started
                } else {
                    // Stopped while connecting.
                    Task.detached { started.stop() }
                }
            } catch {
                if current == generation {
                    phase = .failed(ErrorText.message(error))
                }
            }
        }
    }

    func stop() {
        generation += 1
        sink?.cancel()
        sink = nil
        let old = stream
        stream = nil
        // `stop` may wait for the engine's stream thread; keep it off the main actor.
        Task.detached { old?.stop() }
        layer.flushAndRemoveImage()
        phase = .idle
    }

    private var isFinished: Bool {
        switch phase {
        case .ended, .failed: return true
        case .idle, .connecting, .playing: return false
        }
    }

    private func firstFrame(generation: Int) {
        guard generation == self.generation else { return }
        phase = .playing
    }

    private func ended(_ kind: StreamEndKind, generation: Int) {
        guard generation == self.generation else { return }
        phase = .ended(kind)
    }
}
