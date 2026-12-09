import PeeperKit
import SwiftUI

/// One camera in the grid: a 16:9 sub-stream with the name and the state over it. The stream runs
/// only while the tile is on screen and the app is in the foreground.
struct CameraTileView: View {
    let row: CameraRow
    @EnvironmentObject private var store: EngineStore
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var session = LiveSession()

    var body: some View {
        ZStack(alignment: .bottomLeading) {
            VideoView(layer: session.layer,
                      accessibilityLabel: L10n.format("camera.video.accessibility", row.name))
            LinearGradient(colors: [.clear, .black.opacity(0.7)], startPoint: .center, endPoint: .bottom)
            VStack(alignment: .leading, spacing: 2) {
                Text(row.name)
                    .font(.subheadline.weight(.semibold))
                    .lineLimit(1)
                StateBadge(state: shownState)
            }
            .foregroundStyle(.white)
            .padding(10)
            // The text sits on a dark gradient in both modes, so use the dark-mode state colours.
            .environment(\.colorScheme, .dark)
        }
        .aspectRatio(16 / 9, contentMode: .fit)
        .background(Hearth.bgTile)
        .clipShape(RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(Hearth.border, lineWidth: 1))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(L10n.format("camera.tile.accessibility", row.name, L10n.text(shownState.labelKey)))
        .onAppear { updateStream() }
        .onDisappear { session.stop() }
        .onChange(of: scenePhase) { _ in updateStream() }
        .onChange(of: row.state) { _ in updateStream() }
    }

    /// The engine's state, unless the stream itself ended or is still connecting.
    private var shownState: TileKind {
        switch session.phase {
        case .connecting: return .connecting
        case .ended(let kind): return kind.tileState
        case .idle, .playing, .failed: return row.state
        }
    }

    /// An offline or failed camera is not asked to stream: the engine holds it offline with a
    /// backoff after a failed stream, and a wrong password must not be retried.
    private func updateStream() {
        if scenePhase == .active, row.hasLive, row.state.wantsStream {
            session.start(store: store, cameraId: row.id, quality: .sub)
        } else {
            session.stop()
        }
    }
}
