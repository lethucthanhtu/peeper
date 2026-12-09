import PeeperKit
import SwiftUI

/// The camera screen: main-stream video, a state pill, an end message with Retry, snapshot and a
/// PTZ pad (`PtzPad`). The picture zooms with a pinch, pans with a drag and resets with a double
/// tap. iOS only scales the picture (no sharpening pass, ADR-0053), so there is no Sharper zoom chip.
///
/// Full screen (D12): the More menu turns it on, and turning the phone to landscape does too. It
/// hides the bars and shows the video edge to edge on black; one tap shows or hides the controls.
/// The More menu also renames or removes the camera and lists what is not on mobile yet.
struct CameraDetailView: View {
    let cameraId: String
    @EnvironmentObject private var store: EngineStore
    @Environment(\.dismiss) private var dismiss
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @StateObject private var session = LiveSession()
    @State private var toastMessage: String?
    @State private var edit: CameraEdit?
    @State private var newName = ""
    @State private var fullscreenChosen = false
    @State private var controlsHidden = false
    @State private var zoom = ZoomState()
    // Running bases of the pinch and the drag. @GestureState puts them back when a gesture ends
    // *or is cancelled* (an incoming call, a system swipe), so the next gesture starts clean.
    @GestureState private var lastMagnification: Double = 1
    @GestureState private var lastDrag: CGSize = .zero

    /// Landscape on a phone is always full screen; in portrait the user chooses it.
    private var isFullscreen: Bool { fullscreenChosen || verticalSizeClass == .compact }

    var body: some View {
        Group {
            if let row = store.camera(id: cameraId) {
                if isFullscreen { fullscreen(row) } else { portrait(row) }
            } else {
                missing
            }
        }
        .navigationTitle(store.camera(id: cameraId)?.name ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(isFullscreen ? .hidden : .automatic, for: .navigationBar, .tabBar)
        .statusBarHidden(isFullscreen)
        .persistentSystemOverlays(isFullscreen ? .hidden : .automatic)
        .toolbar {
            ToolbarItemGroup(placement: .navigationBarTrailing) {
                if let row = store.camera(id: cameraId) {
                    if row.hasLive {
                        Button { takeSnapshot() } label: { Image(systemName: "camera") }
                            .accessibilityLabel(L10n.text("camera.snapshot"))
                    }
                    moreMenu(row)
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
        .toast($toastMessage)
        .cameraEditing($edit, newName: $newName, onRemoved: { dismiss() })
    }

    // MARK: Layouts

    private func portrait(_ row: CameraRow) -> some View {
        VStack(spacing: 0) {
            ZStack(alignment: .bottom) {
                zoomableVideo(row)
                if row.hasPtz { PtzPad(cameraId: cameraId) }
            }
            .aspectRatio(16 / 9, contentMode: .fit)
            .background(Hearth.bgTile)
            .overlay(alignment: .topLeading) { statePill(row).padding(12) }
            .overlay(alignment: .topTrailing) { zoomBar.padding(8) }
            status(row)
            Spacer(minLength: 0)
        }
        .background(Hearth.bgApp)
    }

    private func fullscreen(_ row: CameraRow) -> some View {
        ZStack {
            Color.black.ignoresSafeArea()
            zoomableVideo(row)
                .aspectRatio(16 / 9, contentMode: .fit)
                .ignoresSafeArea()
            if !controlsHidden {
                VStack(spacing: 0) {
                    HStack(alignment: .top) {
                        exitButton
                        statePill(row)
                        Spacer()
                        zoomBar
                    }
                    .padding(12)
                    Spacer()
                    status(row)
                    if row.hasPtz { PtzPad(cameraId: cameraId) }
                }
                .transition(.opacity)
            }
        }
    }

    /// In landscape the bars are gone, so this is the way back; after Full screen it leaves full screen.
    private var exitButton: some View {
        Button {
            if fullscreenChosen { fullscreenChosen = false } else { dismiss() }
        } label: {
            Image(systemName: fullscreenChosen ? "arrow.down.right.and.arrow.up.left" : "chevron.backward")
                .font(.title3)
                .foregroundStyle(.white)
                .frame(width: 44, height: 44)
                .background(.ultraThinMaterial, in: Circle())
                .environment(\.colorScheme, .dark)
        }
        .accessibilityLabel(L10n.text(fullscreenChosen ? "camera.fullscreen.exit" : "action.back"))
    }

    @ViewBuilder
    private func status(_ row: CameraRow) -> some View {
        if case .ended(let kind) = session.phase {
            endBar(row, message: L10n.text(kind.messageKey))
        } else if case .failed(let message) = session.phase {
            endBar(row, message: message)
        } else if !row.hasLive {
            Text(L10n.text("camera.noLive"))
                .foregroundStyle(isFullscreen ? .white : Hearth.textMuted)
                .padding(16)
        }
    }

    /// The camera was removed (here or on another device): say so instead of a blank screen.
    private var missing: some View {
        VStack(spacing: 12) {
            Image(systemName: "video.slash").font(.largeTitle).foregroundStyle(Hearth.textMuted)
            Text(L10n.text("camera.missing")).font(.headline).foregroundStyle(Hearth.text)
            Text(L10n.text("camera.missing.body"))
                .multilineTextAlignment(.center)
                .foregroundStyle(Hearth.textMuted)
            Button(L10n.text("action.back")) { dismiss() }
                .buttonStyle(.borderedProminent)
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Hearth.bgApp)
    }

    private func moreMenu(_ row: CameraRow) -> some View {
        Menu {
            Button {
                withAnimation { fullscreenChosen = true; controlsHidden = false }
            } label: {
                Label(L10n.text("camera.fullscreen"), systemImage: "arrow.up.left.and.arrow.down.right")
            }
            CameraEditButtons(row: row, edit: $edit, newName: $newName)
            Divider()
            MissingFeatureItems(hasPtz: row.hasPtz)
        } label: {
            Image(systemName: "ellipsis.circle")
        }
        .accessibilityLabel(L10n.text("camera.more"))
    }

    // MARK: Zoom

    private func zoomableVideo(_ row: CameraRow) -> some View {
        GeometryReader { geo in
            VideoView(layer: session.layer,
                      accessibilityLabel: L10n.format("camera.video.accessibility", row.name))
                .frame(width: geo.size.width, height: geo.size.height)
                .scaleEffect(zoom.scale)
                .offset(x: zoom.panX * geo.size.width, y: zoom.panY * geo.size.height)
                .contentShape(Rectangle())
                .gesture(magnify)
                .simultaneousGesture(pan(in: geo.size))
                .onTapGesture(count: 2) { withAnimation(.easeOut(duration: 0.2)) { zoom = zoom.reset() } }
                .onTapGesture {
                    guard isFullscreen else { return }
                    withAnimation(.easeOut(duration: 0.2)) { controlsHidden.toggle() }
                }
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
                // Pan has VoiceOver actions too (WCAG 2.5.1). "Left" shows more of the left side,
                // the same way a finger drag to the right does.
                .accessibilityActions {
                    if zoom.isZoomed {
                        Button(L10n.text("camera.zoom.pan.left")) { zoom = zoom.panned(dx: 0.2, dy: 0) }
                        Button(L10n.text("camera.zoom.pan.right")) { zoom = zoom.panned(dx: -0.2, dy: 0) }
                        Button(L10n.text("camera.zoom.pan.up")) { zoom = zoom.panned(dx: 0, dy: 0.2) }
                        Button(L10n.text("camera.zoom.pan.down")) { zoom = zoom.panned(dx: 0, dy: -0.2) }
                        Button(L10n.text("camera.zoom.reset")) { zoom = zoom.reset() }
                    }
                }
        }
        .clipped()
    }

    private var magnify: some Gesture {
        MagnificationGesture()
            .updating($lastMagnification) { value, last, _ in
                // `value` is cumulative since the pinch began, so apply only the change since last time.
                let factor = Double(value) / last
                last = Double(value)
                zoom = zoom.zoomed(by: factor)
            }
    }

    private func pan(in size: CGSize) -> some Gesture {
        DragGesture(minimumDistance: 4)
            .updating($lastDrag) { value, last, _ in
                // `translation` is cumulative since the drag began; keep a running base, and move it
                // on every change, even at 1x, so a drag that starts unzoomed does not jump later.
                let dx = Double(value.translation.width - last.width)
                let dy = Double(value.translation.height - last.height)
                last = value.translation
                guard zoom.isZoomed, size.width > 0, size.height > 0 else { return }
                zoom = zoom.panned(dx: dx / Double(size.width), dy: dy / Double(size.height))
            }
    }

    /// The zoom level, shown only while the picture is zoomed.
    @ViewBuilder
    private var zoomBar: some View {
        if zoom.isZoomed {
            Text(SharperZoom.label(scale: zoom.scale))
                .font(.caption.monospacedDigit())
                .foregroundStyle(.white)
                .padding(.horizontal, 10).padding(.vertical, 6)
                .background(.ultraThinMaterial, in: Capsule())
                .environment(\.colorScheme, .dark)
                .accessibilityLabel(L10n.format("camera.zoom.level", SharperZoom.label(scale: zoom.scale)))
        }
    }

    /// Always on dark glass over video, so the dark-mode state colours keep their contrast.
    private func statePill(_ row: CameraRow) -> some View {
        let kind: TileKind = session.phase == .playing ? .live : row.state
        return StateBadge(state: kind)
            .padding(.horizontal, 10).padding(.vertical, 6)
            .background(.ultraThinMaterial, in: Capsule())
            .environment(\.colorScheme, .dark)
    }

    private func endBar(_ row: CameraRow, message: String) -> some View {
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: "exclamationmark.circle")
                Text(message)
                Spacer()
            }
            .foregroundStyle(Hearth.text)
            if row.source == .lan { LocalNetworkNotice() }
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
            var outcome = PhotoSaver.Outcome.failed
            if let jpeg = try? await store.snapshot(cameraId: cameraId) {
                outcome = await PhotoSaver.save(jpeg)
            }
            toastMessage = L10n.text(outcome == .saved ? "camera.snapshot.saved" : "camera.snapshot.failed")
        }
    }
}
