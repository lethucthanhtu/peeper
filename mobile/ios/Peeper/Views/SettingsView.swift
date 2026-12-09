import PeeperKit
import SwiftUI

/// Settings: appearance, language (iOS keeps it per app in the system Settings), cloud accounts
/// (with a confirmation that names the account before removal), add an account, the read-only
/// decoder row, versions, licences and the sideload note.
struct SettingsView: View {
    @EnvironmentObject private var store: EngineStore
    @AppStorage(AppearanceChoice.storageKey) private var appearance = AppearanceChoice.system.rawValue
    @State private var adding = false
    @State private var removing: CloudAccountInfo?
    @State private var message: String?

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Picker(L10n.text("settings.appearance"), selection: $appearance) {
                        ForEach(AppearanceChoice.allCases, id: \.rawValue) { choice in
                            Text(L10n.text(choice.labelKey)).tag(choice.rawValue)
                        }
                    }
                    Button { SystemSettings.open() } label: {
                        LabeledContent(L10n.text("settings.language")) {
                            Image(systemName: "arrow.up.forward.app").foregroundStyle(Hearth.textMuted)
                        }
                    }
                    .foregroundStyle(Hearth.text)
                }
                accountsSection
                // Read-only: AVSampleBufferDisplayLayer decodes through VideoToolbox and iOS picks
                // the decoder itself, so there is no software choice to offer.
                Section(header: Text(L10n.text("settings.decoding")),
                        footer: Text(L10n.text("settings.decoding.footer"))) {
                    LabeledContent(L10n.text("settings.decoding.label"), value: L10n.text("settings.decoding.value"))
                }
                Section(header: Text(L10n.text("settings.about"))) {
                    LabeledContent(L10n.text("settings.version"), value: appVersion)
                    LabeledContent(L10n.text("settings.engineVersion"), value: store.engineVersion)
                    NavigationLink(L10n.text("settings.licences")) {
                        ScrollView {
                            Text(L10n.text("settings.licences.body"))
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding()
                        }
                        .background(Hearth.bgApp)
                        .navigationTitle(L10n.text("settings.licences"))
                    }
                }
                Section {
                    Text(L10n.text("settings.sideload"))
                        .font(.footnote)
                        .foregroundStyle(Hearth.textMuted)
                }
            }
            .scrollContentBackground(.hidden)
            .background(Hearth.bgApp)
            .navigationTitle(L10n.text("settings.title"))
            .sheet(isPresented: $adding) { AddCameraView() }
            .confirmationDialog(removeTitle,
                                isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                                titleVisibility: .visible) {
                Button(L10n.text("action.remove"), role: .destructive) { remove() }
                Button(L10n.text("action.cancel"), role: .cancel) { removing = nil }
            } message: {
                Text(L10n.text("settings.accounts.remove.body"))
            }
            .toast($message)
        }
    }

    /// Remove is a swipe action and a full-size button, so it is easy to hit and easy to find.
    private var accountsSection: some View {
        Section(header: Text(L10n.text("settings.accounts"))) {
            if store.accounts.isEmpty {
                Text(L10n.text("settings.accounts.empty")).foregroundStyle(Hearth.textMuted)
            } else {
                ForEach(store.accounts, id: \.id) { account in
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(account.label).font(.body)
                            Text(L10n.format(Plural.key("settings.accounts.row", count: Int(account.cameras)),
                                             brandName(account.brand), Int32(account.cameras)))
                                .font(.caption).foregroundStyle(Hearth.textMuted)
                        }
                        Spacer()
                        Button(L10n.text("settings.accounts.remove"), role: .destructive) { removing = account }
                            .buttonStyle(.bordered)
                    }
                    .swipeActions {
                        Button(L10n.text("action.remove"), role: .destructive) { removing = account }
                    }
                }
            }
            Button(L10n.text("action.add")) { adding = true }
        }
    }

    private var removeTitle: String {
        guard let removing else { return "" }
        return L10n.format("settings.accounts.remove.title", removing.label)
    }

    private func remove() {
        guard let id = removing?.id else { return }
        removing = nil
        Task {
            do { try await store.removeAccount(id: id) } catch { message = ErrorText.message(error) }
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
