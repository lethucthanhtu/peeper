import SwiftUI

/// The three tabs: cameras, notifications (with an unread badge that also has a spoken label) and
/// settings. When the engine never started, the tabs are replaced by the startup error and Try again.
struct RootTabView: View {
    @EnvironmentObject private var store: EngineStore

    var body: some View {
        if let message = store.startupError {
            VStack(spacing: 12) {
                Image(systemName: "exclamationmark.triangle")
                    .font(.largeTitle)
                    .foregroundStyle(Hearth.tone(.bad))
                Text(message)
                    .multilineTextAlignment(.center)
                    .foregroundStyle(Hearth.text)
                Button(L10n.text("action.retry")) { store.retryStart() }
                    .buttonStyle(.borderedProminent)
                    .accessibilityIdentifier("startup.retry")
            }
            .padding(32)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Hearth.bgApp)
        } else {
            TabView {
                CameraListView()
                    .tabItem { Label(L10n.text("tab.cameras"), systemImage: "video") }
                NotificationsView()
                    .tabItem {
                        Label(L10n.text("tab.notifications"), systemImage: "bell")
                            .accessibilityLabel(store.unreadCount > 0
                                ? L10n.format("tab.unreadBadge", store.unreadCount)
                                : L10n.text("tab.notifications"))
                    }
                    .badge(store.unreadCount)
                SettingsView()
                    .tabItem { Label(L10n.text("tab.settings"), systemImage: "gearshape") }
            }
        }
    }
}
