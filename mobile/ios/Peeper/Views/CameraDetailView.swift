import PeeperKit
import SwiftUI

/// The camera screen: main-stream video, a state pill, an end message with Retry, snapshot and a
/// PTZ pad (press and hold to move, release to stop; VoiceOver users get a single nudge action).
/// The picture zooms with a pinch, pans with a drag and resets with a double tap; while zoomed a
/// quiet chip shows (and flips) the Sharper zoom setting.
struct CameraDetailView: View {
    let cameraId: String
    @EnvironmentObject private var store: EngineStore
    @StateObject private var session = LiveSession()
    @State private var snapshotAlert: PhotoSaver.Outcome?
    @State private var holding = false
    @State private var zoom = ZoomState()
    @State private var lastMagnification: Double = 1
    @State private var lastDrag: CGSize = .zero
    @State private var sharpActive = false
    @AppStorage(SharperZoomMode.storageKey) private var sharperZoomRaw = SharperZoomMode.auto.rawValue

    private var sharperZoom: SharperZoomMode { SharperZoomMode(storage: sharperZoomRaw) }

    private enum Move: CaseIterable {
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
        VStack(spacing: 0) {
            if let row = store.camera(id: cameraId) {
                ZStack(alignment: .bottom) {
                    zoomableVideo(row)
                    if row.hasPtz { ptzPad }
                }
                .aspectRatio(16 / 9, contentMode: .fit)
                .background(Hearth.bgTile)
                .overlay(alignment: .topLeading) { statePill(row).padding(12) }
                .overlay(alignment: .topTrailing) { zoomBar.padding(8) }
                if case .ended(let kind) = session.phase {
                    endBar(message: L10n.text(kind.messageKey))
                } else if case .failed(let message) = session.phase {
                    endBar(message: message)
                } else if !row.hasLive {
                    Text(L10n.text("camera.noLive"))
                        .foregroundStyle(Hearth.textMuted)
                        .padding(16)
                }
            }
            Spacer(minLength: 0)
        }
        .background(Hearth.bgApp)
        .navigationTitle(store.camera(id: cameraId)?.name ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .navigationBarTrailing) {
                if store.camera(id: cameraId)?.hasLive == true {
                    Button { takeSnapshot() } label: { Image(systemName: "camera") }
                        .accessibilityLabel(L10n.text("camera.snapshot"))
                }
            }
        }
        .onAppear {
            if store.camera(id: cameraId)?.hasLive == true {
                session.start(store: store, cameraId: cameraId, quality: .main)
            }
        }
        .onDisappear {
            session.stop()
            Task { await store.ptzStop(cameraId: cameraId) }
        }
        .alert(snapshotAlert == .saved ? L10n.text("camera.snapshot.saved") : L10n.text("camera.snapshot.failed"),
               isPresented: Binding(get: { snapshotAlert != nil }, set: { if !$0 { snapshotAlert = nil } })) {
            Button(L10n.text("action.close")) { snapshotAlert = nil }
        }
    }

    // MARK: Zoom

    private func zoomableVideo(_ row: CameraRow) -> some View {
        GeometryReader { geo in
            VideoView(layer: session.layer,
                      accessibilityLabel: L10n.format("camera.video.accessibility", row.name),
                      sharper: sharpActive && sharperZoom == .auto)
                .frame(width: geo.size.width, height: geo.size.height)
                .scaleEffect(zoom.scale)
                .offset(x: zoom.panX * geo.size.width, y: zoom.panY * geo.size.height)
                .contentShape(Rectangle())
                .gesture(magnify)
                .simultaneousGesture(pan(in: geo.size))
                .onTapGesture(count: 2) { withAnimation(.easeOut(duration: 0.2)) { zoom = zoom.reset() } }
                // VoiceOver cannot pinch: the element is adjustable instead (swipe up or down).
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(L10n.format("camera.video.accessibility", row.name))
                .accessibilityValue(zoom.isZoomed ? L10n.format("camera.zoom.level", SharperZoom.label(scale: zoom.scale)) : "")
                .accessibilityHint(L10n.text("camera.zoom.hint"))
                .accessibilityAddTraits(.isImage)
                .accessibilityAdjustableAction { direction in
                    switch direction {
                    case .increment: zoom = zoom.zoomed(by: 1.25)
                    case .decrement: zoom = zoom.zoomed(by: 0.8)
                    @unknown default: break
                    }
                }
                .accessibilityAction(named: Text(L10n.text("camera.zoom.reset"))) { zoom = zoom.reset() }
        }
        .clipped()
        .onChange(of: zoom.scale) { scale in
            sharpActive = SharperZoom.sharpenActive(wasActive: sharpActive, scale: scale)
        }
    }

    private var magnify: some Gesture {
        MagnificationGesture()
            .onChanged { value in
                // `value` is cumulative since the pinch began, so apply only the change since last time.
                let factor = Double(value) / lastMagnification
                lastMagnification = Double(value)
                zoom = zoom.zoomed(by: factor)
            }
            .onEnded { _ in lastMagnification = 1 }
    }

    private func pan(in size: CGSize) -> some Gesture {
        DragGesture(minimumDistance: 4)
            .onChanged { value in
                guard zoom.isZoomed, size.width > 0, size.height > 0 else { return }
                // `translation` is cumulative since the drag began; keep a running base instead.
                let dx = Double(value.translation.width - lastDrag.width) / Double(size.width)
                let dy = Double(value.translation.height - lastDrag.height) / Double(size.height)
                lastDrag = value.translation
                zoom = zoom.panned(dx: dx, dy: dy)
            }
            .onEnded { _ in lastDrag = .zero }
    }

    /// The zoom level and the Sharper zoom chip, shown only while the picture is zoomed.
    @ViewBuilder
    private var zoomBar: some View {
        if zoom.isZoomed {
            HStack(spacing: 6) {
                Text(SharperZoom.label(scale: zoom.scale))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.white)
                    .padding(.horizontal, 10).padding(.vertical, 6)
                    .background(.ultraThinMaterial, in: Capsule())
                    .accessibilityLabel(L10n.format("camera.zoom.level", SharperZoom.label(scale: zoom.scale)))
                if let chip = SharpChip.chip(mode: sharperZoom, pastThreshold: sharpActive) {
                    Button { sharperZoomRaw = chip.tapped.rawValue } label: {
                        Text(L10n.text(chip.labelKey))
                            .font(.caption)
                            .foregroundStyle(chip == .on ? Color.white : Color.white.opacity(0.7))
                            .padding(.horizontal, 10).padding(.vertical, 6)
                            .background(.ultraThinMaterial, in: Capsule())
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L10n.text(chip.accessibilityKey))
                }
            }
        }
    }

    private func statePill(_ row: CameraRow) -> some View {
        let kind: TileKind = session.phase == .playing ? .live : row.state
        return StateBadge(state: kind)
            .padding(.horizontal, 10).padding(.vertical, 6)
            .background(.ultraThinMaterial, in: Capsule())
    }

    private func endBar(message: String) -> some View {
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: "exclamationmark.circle")
                Text(message)
                Spacer()
            }
            .foregroundStyle(Hearth.text)
            Button(L10n.text("action.retry")) {
                session.start(store: store, cameraId: cameraId, quality: .main)
            }
            .buttonStyle(.borderedProminent)
        }
        .padding(12)
        .background(Hearth.bgRaised)
        .overlay(RoundedRectangle(cornerRadius: 8).stroke(Hearth.border, lineWidth: 1))
        .padding(16)
    }

    private func takeSnapshot() {
        Task {
            do {
                let jpeg = try await store.snapshot(cameraId: cameraId)
                snapshotAlert = await PhotoSaver.save(jpeg)
            } catch {
                snapshotAlert = .failed
            }
        }
    }

    // MARK: PTZ

    private var ptzPad: some View {
        VStack(spacing: 6) {
            HStack(spacing: 6) { control(.up); control(.down) }
            HStack(spacing: 6) { control(.left); control(.zoomOut); control(.zoomIn); control(.right) }
        }
        .padding(12)
    }

    private func control(_ move: Move) -> some View {
        Image(systemName: move.symbol)
            .font(.title2)
            .foregroundStyle(.white)
            .frame(width: 48, height: 48)
            .background(.ultraThinMaterial, in: Circle())
            .contentShape(Circle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { _ in
                        guard !holding else { return }
                        holding = true
                        send(move)
                    }
                    .onEnded { _ in
                        holding = false
                        Task { await store.ptzStop(cameraId: cameraId) }
                    })
            .accessibilityElement()
            .accessibilityLabel(L10n.text(move.labelKey))
            .accessibilityAddTraits(.isButton)
            .accessibilityAction {
                // A single short nudge; press-and-hold is not available through VoiceOver.
                Task {
                    let (pan, tilt, zoom) = move.vector
                    await store.ptzMove(cameraId: cameraId, pan: pan, tilt: tilt, zoom: zoom)
                    try? await Task.sleep(nanoseconds: 400_000_000)
                    await store.ptzStop(cameraId: cameraId)
                }
            }
    }

    private func send(_ move: Move) {
        let (pan, tilt, zoom) = move.vector
        Task { await store.ptzMove(cameraId: cameraId, pan: pan, tilt: tilt, zoom: zoom) }
    }
}
