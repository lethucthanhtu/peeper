import PeeperKit
import SwiftUI

/// The camera grid: source chips, two columns of 16:9 tiles, an add button and an empty state.
struct CameraListView: View {
    @EnvironmentObject private var store: EngineStore
    @State private var filter: SourceFilter = .all
    @State private var adding = false

    private let columns = [GridItem(.flexible(), spacing: 12), GridItem(.flexible(), spacing: 12)]

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                FilterChips(filters: Array(SourceFilter.allCases),
                            count: { CameraFilters.counts(store.cameras)[$0] ?? 0 },
                            label: { L10n.text($0.labelKey) },
                            selection: $filter)
                if visible.isEmpty {
                    emptyState
                } else {
                    ScrollView {
                        LazyVGrid(columns: columns, spacing: 12) {
                            ForEach(visible) { row in
                                NavigationLink(value: row.id) {
                                    CameraTileView(row: row)
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .padding(16)
                    }
                }
            }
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
