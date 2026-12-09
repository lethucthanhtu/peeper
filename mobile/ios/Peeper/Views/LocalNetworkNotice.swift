import PeeperKit
import SwiftUI
import UIKit

/// One sentence and an Open Settings button, shown where a LAN camera needs the network and iOS
/// has Local Network turned off for Peeper. Shows nothing while access is allowed or unknown.
/// The outer VStack is always there (even empty), so its `.task` runs; a `Group` would pass the
/// modifier to its children and, with none, never check. In a Form, use it as a section footer
/// so the empty state does not leave a blank row.
struct LocalNetworkNotice: View {
    @Environment(\.scenePhase) private var scenePhase
    @State private var verdict: LocalNetworkVerdict = .unknown

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if verdict == .denied {
                VStack(alignment: .leading, spacing: 8) {
                    Label(L10n.text("localNetwork.denied"), systemImage: "wifi.exclamationmark")
                        .foregroundStyle(Hearth.text)
                    Button(L10n.text("action.openSettings")) { SystemSettings.open() }
                        .buttonStyle(.bordered)
                }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Hearth.bgRaised, in: RoundedRectangle(cornerRadius: 8))
            }
        }
        // Checked again on return from Settings, so the notice goes away once access is on.
        .task(id: scenePhase) {
            if scenePhase == .active { verdict = await LocalNetworkProbe.check() }
        }
    }
}

/// Opens Peeper's page in the iOS Settings app (permissions, language).
enum SystemSettings {
    @MainActor
    static func open() {
        guard let url = URL(string: UIApplication.openSettingsURLString) else { return }
        UIApplication.shared.open(url)
    }
}
