import PeeperKit
import SwiftUI

/// The PTZ pad over the video. Press and hold moves the camera until release; a quick tap moves
/// it one step (`PtzStep`). Stop is also sent when iOS cancels the touch (an incoming call, a
/// system swipe), because the pressed button lives in @GestureState, which resets on cancel too.
/// VoiceOver users get the same one-step move as a button action.
struct PtzPad: View {
    let cameraId: String
    @EnvironmentObject private var store: EngineStore
    @GestureState private var pressed: Move?
    @State private var pressStart: Date?
    /// Counts presses, so the delayed stop of a tap never cuts short the press that follows it.
    @State private var pressCount = 0
    @ScaledMetric(relativeTo: .title2) private var buttonSize: CGFloat = 48

    enum Move: CaseIterable {
        case up, down, left, right, zoomIn, zoomOut

        var symbol: String {
            switch self {
            case .up: return "chevron.up"
            case .down: return "chevron.down"
            case .left: return "chevron.left"
            case .right: return "chevron.right"
            case .zoomIn: return "plus.magnifyingglass"
            case .zoomOut: return "minus.magnifyingglass"
            }
        }

        var labelKey: String {
            switch self {
            case .up: return "camera.ptz.up"
            case .down: return "camera.ptz.down"
            case .left: return "camera.ptz.left"
            case .right: return "camera.ptz.right"
            case .zoomIn: return "camera.zoom.in"
            case .zoomOut: return "camera.zoom.out"
            }
        }

        /// pan, tilt, zoom at a moderate speed.
        var vector: (Float, Float, Float) {
            switch self {
            case .up: return (0, 0.5, 0)
            case .down: return (0, -0.5, 0)
            case .left: return (-0.5, 0, 0)
            case .right: return (0.5, 0, 0)
            case .zoomIn: return (0, 0, 0.5)
            case .zoomOut: return (0, 0, -0.5)
            }
        }
    }

    var body: some View {
        VStack(spacing: 6) {
            HStack(spacing: 6) { control(.up); control(.down) }
            HStack(spacing: 6) { control(.left); control(.zoomOut); control(.zoomIn); control(.right) }
        }
        .padding(12)
        .onChange(of: pressed) { move in
            if let move { pressBegan(move) } else { pressEnded() }
        }
    }

    private func control(_ move: Move) -> some View {
        Image(systemName: move.symbol)
            .font(.title2)
            .foregroundStyle(.white)
            .frame(width: buttonSize, height: buttonSize)
            .background(.ultraThinMaterial, in: Circle())
            .environment(\.colorScheme, .dark)
            .contentShape(Circle())
            .gesture(DragGesture(minimumDistance: 0).updating($pressed) { _, state, _ in state = move })
            .accessibilityElement()
            .accessibilityLabel(L10n.text(move.labelKey))
            .accessibilityAddTraits(.isButton)
            .accessibilityAction { step(move) }
    }

    private func pressBegan(_ move: Move) {
        guard pressStart == nil else { return }
        pressStart = Date()
        pressCount += 1
        let (pan, tilt, zoom) = move.vector
        Task { await store.ptzMove(cameraId: cameraId, pan: pan, tilt: tilt, zoom: zoom) }
    }

    private func pressEnded() {
        guard let start = pressStart else { return }
        pressStart = nil
        let delay = PtzStep.stopDelay(heldFor: Date().timeIntervalSince(start))
        let press = pressCount
        Task {
            if delay > 0 { try? await Task.sleep(nanoseconds: UInt64(delay * 1_000_000_000)) }
            // A new press started meanwhile: it sends its own stop.
            guard press == pressCount else { return }
            await store.ptzStop(cameraId: cameraId)
        }
    }

    /// One step, for VoiceOver: press-and-hold is not available there.
    private func step(_ move: Move) {
        Task {
            let (pan, tilt, zoom) = move.vector
            await store.ptzMove(cameraId: cameraId, pan: pan, tilt: tilt, zoom: zoom)
            try? await Task.sleep(nanoseconds: UInt64(PtzStep.stepDuration * 1_000_000_000))
            await store.ptzStop(cameraId: cameraId)
        }
    }
}
