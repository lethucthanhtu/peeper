import PeeperKit
import SwiftUI

/// Settings: cloud accounts (with a confirmation before removal), add an account, versions,
/// licences and the sideload note.
struct SettingsView: View {
    @EnvironmentObject private var store: EngineStore
    @State private var adding = false
    @State private var removing: CloudAccountInfo?
    @AppStorage(SharperZoomMode.storageKey) private var sharperZoomRaw = SharperZoomMode.auto.rawValue

    var body: some View {
        NavigationStack {
            List {
                Section(header: Text(L10n.text("settings.sharperZoom")),
                        footer: Text(L10n.text("settings.sharperZoom.body"))) {
                    Picker(L10n.text("settings.sharperZoom"), selection: $sharperZoomRaw) {
                        ForEach(SharperZoomMode.allCases, id: \.rawValue) { mode in
                            Text(L10n.text(mode.labelKey)).tag(mode.rawValue)
                        }
                    }
                    .pickerStyle(.segmented)
                }
                Section(header: Text(L10n.text("settings.accounts"))) {
                    if store.accounts.isEmpty {
                        Text(L10n.text("settings.accounts.empty")).foregroundStyle(Hearth.textMuted)
                    } else {
                        ForEach(store.accounts, id: \.id) { account in
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(account.label).font(.body)
                                    Text(L10n.format("settings.accounts.row", brandName(account.brand), Int32(account.cameras)))
                                        .font(.caption).foregroundStyle(Hearth.textMuted)
                                }
                                Spacer()
                                Button(L10n.text("settings.accounts.remove")) { removing = account }
                                    .font(.caption)
                                    .foregroundStyle(Hearth.tone(.bad))
                            }
                        }
                    }
                    Button(L10n.text("action.add")) { adding = true }
                }
                Section(header: Text(L10n.text("settings.about"))) {
                    LabeledContent(L10n.text("settings.version"), value: appVersion)
                    LabeledContent(L10n.text("settings.engineVersion"), value: store.engineVersion)
                    NavigationLink(L10n.text("settings.licences")) {
                        Text(L10n.text("settings.licences.body"))
                            .padding()
                            .navigationTitle(L10n.text("settings.licences"))
                    }
                }
                Section {
                    Text(L10n.text("settings.sideload"))
                        .font(.footnote)
                        .foregroundStyle(Hearth.textMuted)
                }
            }
            .navigationTitle(L10n.text("settings.title"))
            .sheet(isPresented: $adding) { AddCameraView() }
            .confirmationDialog(L10n.text("settings.accounts.remove.title"),
                                isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                                titleVisibility: .visible) {
                Button(L10n.text("action.remove"), role: .destructive) {
                    if let id = removing?.id { Task { try? await store.removeAccount(id: id) } }
                    removing = nil
                }
                Button(L10n.text("action.cancel"), role: .cancel) { removing = nil }
            } message: {
                Text(L10n.text("settings.accounts.remove.body"))
            }
        }
    }

    private var appVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "—"
    }

    private func brandName(_ brand: CloudBrand) -> String {
        switch brand {
        case .ezviz: return "EZVIZ"
        case .imou: return "Imou"
        }
    }
}
