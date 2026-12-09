import PeeperKit
import SwiftUI

/// The notifications tab: filter chips, rows (thumbnail, kind symbol and word, camera, relative
/// time, unread dot plus word) and a "mark all read" button. A row opens its camera when the camera
/// still exists. There are no push alerts yet (D7), so a line under the chips says that alerts
/// arrive only while the app is open.
struct NotificationsView: View {
    @EnvironmentObject private var store: EngineStore
    @State private var filter: NoticeFilter = .all

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                FilterChips(filters: Array(NoticeFilter.allCases),
                            count: { NoticeFilters.counts(store.notices)[$0] ?? 0 },
                            label: { L10n.text($0.labelKey) },
                            selection: $filter)
                foregroundOnlyNotice
                if visible.isEmpty {
                    emptyState
                } else {
                    List(visible) { row in link(row) }
                        .listStyle(.plain)
                        .scrollContentBackground(.hidden)
                        .refreshable { await store.refresh() }
                }
            }
            .background(Hearth.bgApp)
            .navigationTitle(L10n.text("notifications.title"))
            .navigationDestination(for: String.self) { id in CameraDetailView(cameraId: id) }
            .toolbar {
                ToolbarItem(placement: .navigationBarTrailing) {
                    Button(L10n.text("notifications.markRead")) { markAll() }
                        .disabled(store.unreadCount == 0)
                }
            }
        }
    }

    private var visible: [NoticeRow] { NoticeFilters.apply(filter, to: store.notices) }

    private var foregroundOnlyNotice: some View {
        Label(L10n.text("notifications.foregroundOnly"), systemImage: "info.circle")
            .font(.footnote)
            .foregroundStyle(Hearth.textMuted)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16).padding(.vertical, 8)
    }

    /// A row opens its camera; a notice from a removed camera is a plain row.
    @ViewBuilder
    private func link(_ row: NoticeRow) -> some View {
        if store.camera(id: row.cameraId) != nil {
            NavigationLink(value: row.cameraId) { rowView(row) }
        } else {
            rowView(row)
        }
    }

    private var emptyState: some View {
        VStack(spacing: 8) {
            Spacer()
            Image(systemName: "bell.slash").font(.largeTitle).foregroundStyle(Hearth.textFaint)
            Text(L10n.text("notifications.empty")).font(.headline).foregroundStyle(Hearth.text)
            Spacer()
        }
    }

    private func rowView(_ row: NoticeRow) -> some View {
        HStack(spacing: 12) {
            if let picture = row.picture, let ui = UIImage(data: picture) {
                Image(uiImage: ui)
                    .resizable()
                    .aspectRatio(contentMode: .fill)
                    .frame(width: 56, height: 42)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                    .accessibilityLabel(L10n.text("notifications.picture"))
            } else {
                RoundedRectangle(cornerRadius: 6)
                    .fill(Hearth.bgCard)
                    .frame(width: 56, height: 42)
                    .overlay(Image(systemName: row.kind.symbolName).foregroundStyle(Hearth.textFaint))
            }
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 4) {
                    Image(systemName: row.kind.symbolName).font(.caption)
                    Text(L10n.text(row.kind.labelKey)).font(.caption.weight(.medium))
                }
                .foregroundStyle(Hearth.text)
                Text(row.cameraName)
                    .font(row.read ? .subheadline : .subheadline.weight(.semibold))
                    .foregroundStyle(row.read ? Hearth.textMuted : Hearth.text)
                Text(L10n.relative(row.at)).font(.caption).foregroundStyle(Hearth.textFaint)
            }
            Spacer()
            if !row.read {
                HStack(spacing: 4) {
                    Circle().fill(Hearth.accent).frame(width: 8, height: 8)
                    Text(L10n.text("notifications.unread")).font(.caption2).foregroundStyle(Hearth.accent)
                }
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(accessibilityLabel(row))
    }

    /// Kind, camera and time, then "Unread" when it is: the dot alone is not read out.
    private func accessibilityLabel(_ row: NoticeRow) -> String {
        let base = L10n.format("notifications.item.accessibility",
                               L10n.text(row.kind.labelKey), row.cameraName, L10n.relative(row.at))
        return row.read ? base : base + ", " + L10n.text("notifications.unread")
    }

    private func markAll() {
        Task { await store.markNoticesRead() }
    }
}
