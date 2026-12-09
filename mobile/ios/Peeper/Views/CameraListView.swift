import PeeperKit
import SwiftUI

/// The camera grid: source chips, 16:9 tiles in as many columns as fit (two on a portrait phone,
/// more on iPad, in landscape or at small text sizes), an add button, pull to refresh, a spinner
/// before the first load, a load error with Try again, and an empty state. A tile's context menu
/// renames or removes the camera.
struct CameraListView: View {
    @EnvironmentObject private var store: EngineStore
    @State private var filter: SourceFilter = .all
    @State private var adding = false
    @State private var edit: CameraEdit?
    @State private var newName = ""
    /// Tile width that decides the column count; grows with Dynamic Type so large text gets fewer,
    /// wider tiles.
    @ScaledMetric(relativeTo: .subheadline) private var minTileWidth: CGFloat = 160

    private var columns: [GridItem] { [GridItem(.adaptive(minimum: minTileWidth), spacing: 12)] }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                FilterChips(filters: Array(SourceFilter.allCases),
                            count: { CameraFilters.counts(store.cameras)[$0] ?? 0 },
                            label: { L10n.text($0.labelKey) },
                            selection: $filter)
                if let error = store.refreshError { errorBanner(error) }
                if !store.hasLoaded {
                    ProgressView(L10n.text("cameras.loading"))
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else if visible.isEmpty {
                    emptyState
                } else {
                    ScrollView {
                        LazyVGrid(columns: columns, spacing: 12) {
                            ForEach(visible) { row in
                                NavigationLink(value: row.id) {
                                    CameraTileView(row: row)
                                }
                                .buttonStyle(.plain)
                                .contextMenu { CameraEditButtons(row: row, edit: $edit, newName: $newName) }
                            }
                        }
                        .padding(16)
                    }
                    .refreshable { await store.refresh() }
                }
            }
            .cameraEditing($edit, newName: $newName)
            .background(Hearth.bgApp)
            .navigationTitle(L10n.text("cameras.title"))
            .navigationDestination(for: String.self) { id in
                CameraDetailView(cameraId: id)
            }
            .toolbar {
                ToolbarItem(placement: .navigationBarTrailing) {
                    Button {
                        adding = true
                    } label: {
                        Image(systemName: "plus")
                    }
                    .accessibilityLabel(L10n.text("action.addCamera"))
                }
            }
            .sheet(isPresented: $adding) { AddCameraView() }
        }
    }

    private var visible: [CameraRow] { CameraFilters.apply(filter, to: store.cameras) }

    private func errorBanner(_ message: String) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "exclamationmark.triangle").foregroundStyle(Hearth.tone(.bad))
            Text(message).font(.subheadline).foregroundStyle(Hearth.text)
            Spacer()
            Button(L10n.text("action.retry")) { Task { await store.refresh() } }
                .buttonStyle(.bordered)
        }
        .padding(12)
        .background(Hearth.bgRaised)
    }

    private var emptyState: some View {
        VStack(spacing: 8) {
            Spacer()
            Image(systemName: "video.slash")
                .font(.largeTitle)
                .foregroundStyle(Hearth.textFaint)
            Text(L10n.text("cameras.empty.title"))
                .font(.headline)
                .foregroundStyle(Hearth.text)
            Text(L10n.text("cameras.empty.body"))
                .font(.subheadline)
                .multilineTextAlignment(.center)
                .foregroundStyle(Hearth.textMuted)
                .padding(.horizontal, 32)
            Spacer()
        }
    }
}
